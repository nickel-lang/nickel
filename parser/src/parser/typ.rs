//! Types: `forall`, builtin types, enum types, dictionary types and wildcards.

use super::{
    ParseResult, Parser,
    list::ListSpec,
    token::{ATOM_START, BUILTIN_TYPE, T},
};

use crate::{
    ast::typ::{EnumRow, Type, TypeUnr},
    lexer::{NormalToken, Token},
    typ::{DictTypeFlavour, TypeF},
    uniterm::FixTypeVars,
    utils::{mk_enum_type, mk_forall},
};

impl<'ast> Parser<'_, 'ast, '_> {
    /// ```text
    /// typ = forall
    ///     | infix_expr
    /// ```
    ///
    /// A type can't have annotations at the top-level (otherwise `x | a | b` would be ambiguous),
    /// nor be a let-binding, a function, etc.
    pub(super) fn typ(&mut self) -> ParseResult<Type<'ast>> {
        if self.at(T![forall]) {
            self.spanned_type(Self::forall)
        } else {
            self.as_type(Self::infix_expr)
        }
    }

    /// `fixed_type = typ`
    ///
    /// The type variables of the type are fixed (see [FixTypeVars::fix_type_vars]).
    pub(super) fn fixed_type(&mut self) -> ParseResult<Type<'ast>> {
        let start = self.start();
        let typ = self.typ()?;

        // On error, we report the error and keep the type as is.
        Ok(typ
            .clone()
            .fix_type_vars(self.alloc, self.span_from(start))
            .unwrap_or_else(|error| {
                self.report_semantic(error);
                typ
            }))
    }

    /// `forall = "forall" ident+ "." typ`
    pub(super) fn forall(&mut self) -> ParseResult<TypeUnr<'ast>> {
        self.bump(T![forall]);
        let mut vars = vec![self.ident()?];
        while !self.eat(T![.]) {
            vars.push(self.ident()?);
        }
        let body = self.with_recursion(Self::typ)?;
        Ok(mk_forall(self.alloc, vars, body))
    }

    /// `builtin_type = "Dyn" | "Number" | "Bool" | "String"`
    pub(super) fn builtin_type(&mut self) -> TypeUnr<'ast> {
        match self.bump(BUILTIN_TYPE) {
            Token::Normal(NormalToken::Dyn) => TypeF::Dyn,
            Token::Normal(NormalToken::Number) => TypeF::Number,
            Token::Normal(NormalToken::Bool) => TypeF::Bool,
            Token::Normal(NormalToken::String) => TypeF::String,
            _ => unreachable!("not a builtin type"),
        }
    }

    /// `wildcard_type = "_"`
    pub(super) fn wildcard_type(&mut self) -> TypeUnr<'ast> {
        self.bump(T![_]);
        let id = self.next_wildcard_id;
        self.next_wildcard_id += 1;
        TypeF::Wildcard(id)
    }

    /// `array_type = "Array" atom`
    pub(super) fn array_type(&mut self) -> ParseResult<TypeUnr<'ast>> {
        self.bump(T![Array]);
        let elt = self.as_type(Self::atom)?;
        Ok(TypeF::Array(self.alloc.alloc(elt)))
    }

    /// Whether the input starts with a dictionary type, `{ _ : ...` or `{ _ | ...`, rather than
    /// with a record.
    pub(super) fn at_dict_type(&mut self) -> bool {
        self.nth_at(0, T!['{']) && self.nth_at(1, T![_]) && self.nth_at(2, [T![:], T![|]])
    }

    /// ```text
    /// dict_type = "{" "_" ":" typ "}"
    ///           | "{" "_" "|" fixed_type "}"
    /// ```
    ///
    /// Must only be called if [Self::at_dict_type] returns `true`.
    pub(super) fn dict_type(&mut self) -> ParseResult<TypeUnr<'ast>> {
        self.delimited(T!['{'], T!['}'], |p| {
            p.bump(T![_]);

            let (type_fields, flavour) = match p.peek() {
                T![:] => {
                    p.bump(T![:]);
                    (p.typ()?, DictTypeFlavour::Type)
                }
                // Dictionary contracts aren't really types, but we treat them as types at least
                // syntactically. We use a fixed type, to prevent dictionary contracts from
                // capturing type variables that could be in scope: for example, we want
                // `forall a. {_ | a}` to fail (see https://github.com/tweag/nickel/issues/1228).
                T![|] => {
                    p.bump(T![|]);
                    (p.fixed_type()?, DictTypeFlavour::Contract)
                }
                _ => p.unreachable_token(),
            };

            Ok(TypeF::Dict {
                type_fields: p.alloc.alloc(type_fields),
                flavour,
            })
        })
    }

    // test_err recover_enum_type
    // x : [| 'a, 1, 'b |]

    /// `enum_type = "[|" enum_row,* (";" ident)? "|]"`
    pub(super) fn enum_type(&mut self) -> ParseResult<TypeUnr<'ast>> {
        self.delimited(T!["[|"], T!["|]"], |p| {
            let rows = p.parse_list(ListSpec::ENUM_ROWS, Self::enum_row)?;
            let tail = p.after(T![;], Self::ident)?;
            Ok(mk_enum_type(p.alloc, rows, tail))
        })
    }

    /// `enum_row = enum_tag atom?`
    fn enum_row(&mut self) -> ParseResult<EnumRow<'ast>> {
        let id = self.enum_tag()?;
        let typ = if self.at(ATOM_START) {
            let typ: &Type = self.alloc.alloc(self.as_type(Self::atom)?);
            Some(typ)
        } else {
            None
        };

        Ok(EnumRow { id, typ })
    }
}
