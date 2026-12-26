//! Terms: let-bindings, functions, conditionals, imports, infix expressions, applications and
//! atoms.

use std::iter;

use super::{
    ParseResult, Parser,
    list::ListSpec,
    operator::{Assoc, CURRIED_OPERATOR, INFIX_OPERATOR, Infix, Prec, eta_expand_operator},
    primop::{PrimOpSyntax, primop_syntax},
    token::{
        ANNOT_START, ATOM_START, BOOLEAN, BUILTIN_TYPE, ENUM_TAG_START, EXTENDED_IDENT, IDENT,
        STRING_START, T, TERM_START, TokenKind,
    },
};

use crate::{
    ExtendedTerm,
    ast::{Ast, LetBinding, MatchBranch, Node, Number, primop::PrimOp, typ::Type},
    error::ParseError,
    lexer::Token,
    primop_app,
    typ::TypeF,
    uniterm::{UniTerm, UniTermNode},
    utils::{
        AttachToAst, mk_access, mk_import_based_on_filename, mk_import_explicit, mk_let,
        mk_toplevel_let,
    },
};

impl<'ast> Parser<'_, 'ast, '_> {
    // test_err recover_let_missing_body
    // let x = 1 in

    // test_err recover_incomplete_field_access
    // let r = { a = 1 } in r.

    /// `term = uniterm`, converted to a term.
    ///
    /// This is a recovery point: on error, the term is replaced by an error node.
    pub(super) fn term(&mut self) -> Ast<'ast> {
        match self.with_recursion(|p| p.recovering(|p| p.as_term(Self::uniterm))) {
            Ok(term) | Err(term) => term,
        }
    }

    /// ```text
    /// extended_term = term
    ///               | let_bindings
    /// ```
    ///
    /// The second alternative is a top-level let-binding, for the REPL. It must be followed by the
    /// end of the input, and bind a single identifier.
    ///
    /// This is a recovery point, as [Self::term].
    pub(super) fn extended_term(&mut self) -> ExtendedTerm<Ast<'ast>> {
        self.recovering(|p| {
            if !p.nth_at(0, T![let]) {
                return Ok(ExtendedTerm::Term(p.as_term(Self::uniterm)?));
            }

            // Until we reach the end of the input or `in`, we can't tell which alternative it is.
            let start = p.start();
            let (rec, bindings) = p.let_bindings()?;

            if p.nth_at(0, TokenKind::Eof)
                && let Some((id, value)) = mk_toplevel_let(p.alloc, rec, &bindings)
            {
                return Ok(ExtendedTerm::ToplevelLet(id, value));
            }

            let node = p.let_body(rec, bindings);
            Ok(ExtendedTerm::Term(p.convert_to_term(node.into(), start)))
        })
        .unwrap_or_else(ExtendedTerm::Term)
    }

    /// ```text
    /// uniterm = let_in
    ///         | fun
    ///         | if_then_else
    ///         | import
    ///         | forall
    ///         | annotated_infix_expr
    /// ```
    ///
    /// The root of the grammar: a term that hasn't been converted to a term or a type yet.
    pub(super) fn uniterm(&mut self) -> ParseResult<UniTerm<'ast>> {
        Ok(match self.peek() {
            T![let] => self.let_in()?.into(),
            T![fun] => self.fun()?.into(),
            T![if] => self.if_then_else().into(),
            T![import] => self.import()?.into(),
            T![forall] => self.spanned_type(Self::forall)?.into(),
            _ => self.annotated_infix_expr()?,
        })
    }

    /// `annotated_infix_expr = infix_expr annot`
    fn annotated_infix_expr(&mut self) -> ParseResult<UniTerm<'ast>> {
        let start = self.start();
        let expr = self.infix_expr()?;

        if !self.at(ANNOT_START) {
            return Ok(expr);
        }

        let expr = self.convert_to_term(expr, start);
        let annot = self.annot()?;
        Ok(annot.attach_to_ast(self.alloc, expr).into())
    }

    /// `let_in = let_bindings let_body`
    fn let_in(&mut self) -> ParseResult<Node<'ast>> {
        let (rec, bindings) = self.let_bindings()?;
        Ok(self.let_body(rec, bindings))
    }

    /// `let_bindings = "let" "rec"? let_binding,+`
    ///
    /// Returns whether the bindings are recursive. The `in` is left to [Self::let_body].
    fn let_bindings(&mut self) -> ParseResult<(bool, Vec<LetBinding<'ast>>)> {
        self.bump(T![let]);
        self.open(T![in]);
        let rec = self.eat(T![rec]);
        let mut bindings = vec![self.let_binding()?];
        while self.eat(T![,]) && !self.at(T![in]) {
            bindings.push(self.let_binding()?);
        }
        Ok((rec, bindings))
    }

    /// `let_body = "in" term`
    ///
    /// Returns the whole let-binding.
    fn let_body(&mut self, rec: bool, bindings: Vec<LetBinding<'ast>>) -> Node<'ast> {
        self.close(T![in]);
        let body = self.term();
        self.node_or_error(mk_let(self.alloc, rec, bindings, body))
    }

    /// `let_binding = pattern let_annot "=" term`
    fn let_binding(&mut self) -> ParseResult<LetBinding<'ast>> {
        let pattern = self.pattern()?;
        let metadata = self.let_annot()?;
        self.expect_or_insert(T![=]);
        let value = self.term();

        Ok(LetBinding {
            pattern,
            metadata,
            value,
            #[cfg(feature = "incremental-experimental")]
            semantic_hash: Default::default(),
        })
    }

    /// `fun = "fun" pattern_fun+ "=>" term`
    fn fun(&mut self) -> ParseResult<Node<'ast>> {
        self.bump(T![fun]);
        let mut args = vec![self.pattern_fun()?];
        while !self.eat(T![=>]) {
            args.push(self.pattern_fun()?);
        }
        let body = self.term();
        Ok(self.alloc.fun(args, body))
    }

    // test_err recover_if_missing_then
    // if x 1 else 2

    /// `if_then_else = "if" term "then" term "else" term`
    fn if_then_else(&mut self) -> Node<'ast> {
        self.bump(T![if]);
        let cond = self.parse_term_until(T![then]);
        let then_branch = self.parse_term_until(T![else]);
        let else_branch = self.term();

        self.alloc.if_then_else(cond, then_branch, else_branch)
    }

    /// ```text
    /// import = "import" ident
    ///        | "import" standard_static_string "as" enum_tag
    ///        | "import" standard_static_string
    /// ```
    fn import(&mut self) -> ParseResult<Node<'ast>> {
        self.bump(T![import]);

        if self.at(IDENT) {
            let pkg = self.ident()?;
            return Ok(self.alloc.import_package(pkg.ident()));
        }

        let path = self.standard_static_string()?;

        if self.eat(T![as]) {
            let start = self.start();
            let format = self.enum_tag()?;
            let import = mk_import_explicit(self.alloc, path, format, self.span_from(start));
            Ok(self.node_or_error(import))
        } else {
            Ok(mk_import_based_on_filename(self.alloc, path))
        }
    }

    /// `infix_expr = infix(Prec::Any)`
    ///
    /// Anything but annotated terms, let-bindings, functions, conditionals, imports and `forall`s.
    /// This is what can appear in a type annotation.
    pub(super) fn infix_expr(&mut self) -> ParseResult<UniTerm<'ast>> {
        self.infix(Prec::Any)
    }

    /// ```text
    /// infix(min_prec) = "-" infix(Prec::Neg)
    ///                 | "!" infix(Prec::Not)
    ///                 | infix(min_prec) INFIX_OPERATOR infix(prec)
    ///                 | applicative
    /// ```
    ///
    /// An expression whose operators bind tighter than `min_prec`. Prefix operators and
    /// right-associative operators may also bind as tight: `- - x` and `a -> b -> c` are valid.
    /// `prec` is the precedence of the infix operator. This is Pratt parsing: see
    /// [super::operator].
    fn infix(&mut self, min_prec: Prec) -> ParseResult<UniTerm<'ast>> {
        let start = self.start();

        let mut left: UniTerm = match self.peek() {
            T![-] if Prec::Neg >= min_prec => {
                self.bump(T![-]);
                let operand = self.as_term(|p| p.operand(Prec::Neg))?;
                let zero = self.alloc.number(Number::ZERO);
                primop_app!(self.alloc, PrimOp::Sub, zero, operand).into()
            }
            T![!] if Prec::Not >= min_prec => {
                self.bump(T![!]);
                let operand = self.as_term(|p| p.operand(Prec::Not))?;
                primop_app!(self.alloc, PrimOp::BoolNot, operand).into()
            }
            _ => self.applicative()?,
        };

        loop {
            self.expecting(INFIX_OPERATOR);

            let Some((prec, assoc, op)) = Infix::of(self.peek()) else {
                return Ok(left);
            };

            // An operator that binds looser belongs to an enclosing expression. At equal
            // precedence, associativity decides: `(a + b) + c`, but `a -> (b -> c)`.
            if prec < min_prec || (prec == min_prec && assoc == Assoc::Left) {
                return Ok(left);
            }

            // The left operand is converted before consuming the operator, so that its position
            // ends before the operator.
            left = match op {
                Infix::Term(op) => {
                    let left = self.convert_to_term(left, start);
                    self.bump(INFIX_OPERATOR);
                    let right = self.as_term(|p| p.operand(prec))?;
                    op.apply(self.alloc, left, right).into()
                }
                Infix::Arrow => {
                    let domain = self.convert_to_type(left, start);
                    self.bump(INFIX_OPERATOR);
                    let codomain = self.as_type(|p| p.operand(prec))?;
                    let (domain, codomain) = (self.alloc.alloc(domain), self.alloc.alloc(codomain));
                    Type::from(TypeF::Arrow(domain, codomain)).into()
                }
            };
        }
    }

    /// `operand(min_prec) = infix(min_prec)`
    ///
    /// An operand that is parsed recursively.
    fn operand(&mut self, min_prec: Prec) -> ParseResult<UniTerm<'ast>> {
        self.with_recursion(|p| p.infix(min_prec))
    }

    /// `applicative = applicative_head atom*`
    fn applicative(&mut self) -> ParseResult<UniTerm<'ast>> {
        let (head, head_pos) = self.spanned(Self::applicative_head)?;
        let mut args = Vec::new();

        while self.at(ATOM_START) {
            args.push(self.as_term(Self::atom)?);
        }

        if args.is_empty() {
            return Ok(head.with_pos(head_pos));
        }

        // For a general application, we need the head to be a term. We don't support general type
        // applications yet - `Array T` is special cased as a type constructor.
        let head = self.convert_to_term_at(head, head_pos);

        // An enum tag applied to one argument is an enum variant, such as `'Foo {x = 1}`.
        Ok(match (&head.node, args.len()) {
            (Node::EnumVariant { tag, arg: None }, 1) => self.alloc.enum_variant(*tag, args.pop()),
            _ => self.alloc.app(head, args),
        }
        .into())
    }

    /// ```text
    /// applicative_head = array_type
    ///                  | primop_app
    ///                  | match_expr
    ///                  | atom
    /// ```
    fn applicative_head(&mut self) -> ParseResult<UniTerm<'ast>> {
        Ok(match self.peek() {
            T![Array] => self.spanned_type(Self::array_type)?.into(),
            TokenKind::PrimOp => self.primop_app()?.into(),
            T![match] => self.match_expr()?.into(),
            _ => self.atom()?,
        })
    }

    /// ```text
    /// primop_app = "%enum/embed%" ident atom
    ///            | PRIM_OP atom{n}
    /// ```
    ///
    /// where `n` is the arity of the operator (see [super::primop]).
    fn primop_app(&mut self) -> ParseResult<Ast<'ast>> {
        let start = self.start();
        let Token::Normal(token) = self.bump(TokenKind::PrimOp) else {
            unreachable!("not a primitive operator")
        };

        // unwrap(): tokens of kind `PrimOp` always have a syntax (see `TokenKind::of`).
        let (op, arity) = match primop_syntax(&token).unwrap() {
            PrimOpSyntax::EnumEmbed => (PrimOp::EnumEmbed(self.ident()?), 1),
            PrimOpSyntax::Prefix(op, arity) => (op, arity),
            PrimOpSyntax::Disabled { feature } => {
                // The arguments, if any, are parsed as applications of the error node.
                let span = self.span_from(start);
                let error = ParseError::DisabledFeature {
                    feature: feature.into(),
                    span,
                };
                return Ok(self.semantic_error(error, span.into()));
            }
        };

        let mut args = Vec::with_capacity(arity);
        for _ in 0..arity {
            args.push(self.as_term(Self::atom)?);
        }

        Ok(self.alloc.prim_op(op, args).into())
    }

    // test_err recover_match_branch
    // match { 'A => 1, 'B =>, 'C => 3 }

    // test_err recover_match_branch_pattern
    // match { 'A => 1, { => 2, 'C => 3 }

    /// `match_expr = "match" "{" match_branch,* "}"`
    fn match_expr(&mut self) -> ParseResult<Node<'ast>> {
        self.bump(T![match]);
        let branches = self.delimited(T!['{'], T!['}'], |p| {
            p.parse_list(ListSpec::MATCH_BRANCHES, Self::match_branch)
        })?;

        Ok(self.alloc.match_expr(branches))
    }

    /// `match_branch = pattern ("if" term)? "=>" term`
    fn match_branch(&mut self) -> ParseResult<MatchBranch<'ast>> {
        let (pattern, guard) = self.terminated(T![=>], |p| -> ParseResult<_> {
            Ok((p.pattern()?, p.after(T![if], |p| Ok(p.term()))?))
        })?;
        let body = self.term();

        Ok(MatchBranch {
            pattern,
            guard,
            body,
        })
    }

    /// `atom = atom_base field_access*`
    ///
    /// Field accesses are left-associative: `a.b.c` is `(a.b).c`. They are parsed with a loop,
    /// because a rule that starts with itself (`atom = atom field_access`) would recurse forever.
    pub(super) fn atom(&mut self) -> ParseResult<UniTerm<'ast>> {
        let start = self.start();
        let mut atom = self.atom_base()?;

        while self.at(T![.]) {
            let record = self.convert_to_term(atom, start);
            let access = self.field_access(record)?;
            atom = access.spanned(self.pos_from(start)).into();
        }

        Ok(atom)
    }

    // test_err recover_missing_field_access
    // let r = { a = 1 } in r. + 1

    /// `field_access = "." (extended_ident | string)`
    ///
    /// Returns the access to the field of `record`. If the field is missing, this is a dynamic
    /// access, whose field is an error node.
    fn field_access(&mut self, record: Ast<'ast>) -> ParseResult<Node<'ast>> {
        let dot_start = self.start();
        self.bump(T![.]);

        Ok(if self.at(EXTENDED_IDENT) {
            let field = self.extended_ident()?;
            self.alloc
                .prim_op(PrimOp::RecordStatAccess(field), iter::once(record))
        } else if self.at(STRING_START) {
            let field = self.string()?;
            mk_access(self.alloc, field, record)
        } else {
            let field = self.report_missing_field(dot_start);
            self.alloc.prim_op(PrimOp::RecordGet, [field, record])
        })
    }

    /// ```text
    /// atom_base = ident
    ///           | string
    ///           | number_literal
    ///           | boolean
    ///           | "null"
    ///           | enum_tag
    ///           | array
    ///           | dict_type
    ///           | uni_record
    ///           | curried_op
    ///           | parenthesized
    ///           | enum_type
    ///           | wildcard_type
    ///           | builtin_type
    /// ```
    fn atom_base(&mut self) -> ParseResult<UniTerm<'ast>> {
        Ok(match self.peek() {
            kind if IDENT.contains(kind) => UniTermNode::Var(self.ident()?).into(),
            kind if STRING_START.contains(kind) => self.string()?.into(),
            TokenKind::NumLiteral => self.alloc.number(self.number_literal()).into(),
            kind if BOOLEAN.contains(kind) => Node::Bool(self.boolean()).into(),
            T![null] => {
                self.bump(T![null]);
                Node::Null.into()
            }
            kind if ENUM_TAG_START.contains(kind) => {
                let tag = self.enum_tag()?;
                Node::EnumVariant { tag, arg: None }.into()
            }
            T!['['] => self.array()?.into(),
            T!['{'] if self.at_dict_type() => self.spanned_type(Self::dict_type)?.into(),
            T!['{'] => self.uni_record()?.into(),
            T!['('] if self.at_curried_op() => self.curried_op().into(),
            T!['('] => self.parenthesized()?,
            T!["[|"] => self.spanned_type(Self::enum_type)?.into(),
            T![_] => self.spanned_type(|p| Ok(p.wildcard_type()))?.into(),
            kind if BUILTIN_TYPE.contains(kind) => {
                self.spanned_type(|p| Ok(p.builtin_type()))?.into()
            }
            kind => {
                debug_assert!(!ATOM_START.contains(kind), "unhandled atom: {kind:?}");
                // An atom that is missing is usually the start of a missing term.
                self.expecting(TERM_START);
                return Err(self.unexpected());
            }
        })
    }

    // test_err recover_array_element
    // [1, 2 +, 3]

    /// `array = "[" term,* "]"`
    fn array(&mut self) -> ParseResult<Node<'ast>> {
        let elts = self.delimited(T!['['], T![']'], |p| {
            p.parse_list(ListSpec::ARRAY_ELEMENTS, |p| Ok(p.term()))
        })?;

        Ok(self.alloc.array(elts))
    }

    // test_err recover_parenthesized
    // f (1 +) 2

    /// `parenthesized = "(" uniterm ")"`
    ///
    /// The uniterm is a recovery point.
    fn parenthesized(&mut self) -> ParseResult<UniTerm<'ast>> {
        self.delimited(T!['('], T![')'], |p| {
            Ok(p.recovering(Self::uniterm).unwrap_or_else(UniTerm::from))
        })
    }

    /// Whether the input starts with a curried operator, as in `(+)`.
    fn at_curried_op(&mut self) -> bool {
        self.nth_at(0, T!['(']) && self.nth_at(1, CURRIED_OPERATOR) && self.nth_at(2, T![')'])
    }

    /// `curried_op = "(" CURRIED_OPERATOR ")"`
    fn curried_op(&mut self) -> Ast<'ast> {
        self.bump(T!['(']);
        let start = self.start();
        let kind = self.peek();
        self.bump(CURRIED_OPERATOR);
        let pos = self.pos_from(start);
        self.bump(T![')']);

        eta_expand_operator(kind, self.alloc, pos).spanned(pos)
    }
}
