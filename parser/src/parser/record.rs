//! Record literals (which may also be record types) and field paths.

use super::{
    ParseResult, Parser,
    list::ListSpec,
    token::{EXTENDED_IDENT, STRING_START, T},
};

use crate::{
    ast::{
        Ast, Node,
        record::{FieldDef, FieldMetadata, FieldPathElem, Include},
        typ::RecordRows,
    },
    error::ParseError,
    identifier::LocIdent,
    position::TermPos,
    typ::RecordRowsF,
    uniterm::UniRecord,
    utils::{FieldDecl, split_field_decls},
};

impl<'ast> Parser<'_, 'ast, '_> {
    /// `uni_record = "{" (field_decl ",")* (field_decl | "..")? record_tail? "}"`
    ///
    /// A record literal or a record type.
    pub(super) fn uni_record(&mut self) -> ParseResult<UniRecord<'ast>> {
        let start = self.start();
        let (decls, ellipsis, tail) = self.delimited(T!['{'], T!['}'], |p| {
            let (decls, ellipsis) = p.parse_list_with_tail(
                ListSpec::RECORD_FIELDS,
                Self::recovered_field_decl,
                Self::record_ellipsis,
            )?;
            let tail = if p.at(T![;]) {
                Some(p.spanned(Self::record_tail)?)
            } else {
                None
            };

            Ok((decls, ellipsis, tail))
        })?;

        let (fields, includes, errors) = split_field_decls(decls);
        errors
            .into_iter()
            .for_each(|error| self.report_semantic(error));

        Ok(UniRecord {
            fields,
            includes,
            tail,
            open: ellipsis.is_some(),
            pos: self.pos_from(start),
            pos_ellipsis: ellipsis.unwrap_or(TermPos::None),
        })
    }

    /// `".."?`, which makes a record type open. Returns its position.
    fn record_ellipsis(&mut self) -> ParseResult<Option<TermPos>> {
        let start = self.start();
        Ok(self.eat(T![..]).then(|| self.pos_from(start)))
    }

    /// ```text
    /// record_tail = ";" "Dyn"
    ///             | ";" ident
    /// ```
    fn record_tail(&mut self) -> ParseResult<RecordRows<'ast>> {
        self.bump(T![;]);
        if self.eat(T![Dyn]) {
            Ok(RecordRows(RecordRowsF::TailDyn))
        } else {
            Ok(RecordRows(RecordRowsF::TailVar(self.ident()?)))
        }
    }

    // test_err recover_record_field_value
    // { a = 1, b = , c = 3 }

    // test_err recover_record_missing_comma
    // { a = 1 b = 2, c = 3 }

    // test_err recover_record_incomplete_path
    // { a.b. }

    /// Parse a [Self::field_decl] as a recovery point: contrary to the items of other lists, a
    /// broken field isn't dropped, but replaced by a field whose path is an error node.
    fn recovered_field_decl(&mut self) -> ParseResult<FieldDecl<'ast>> {
        Ok(self.recovering(Self::field_decl).unwrap_or_else(|error| {
            FieldDecl::Def(FieldDef {
                pos: error.pos,
                path: self.alloc.alloc_singleton(FieldPathElem::Expr(error)),
                metadata: FieldMetadata::default(),
                value: None,
                #[cfg(feature = "incremental-experimental")]
                semantic_hash: Default::default(),
            })
        }))
    }

    /// ```text
    /// field_decl = include_decl
    ///            | field_def
    /// ```
    fn field_decl(&mut self) -> ParseResult<FieldDecl<'ast>> {
        self.reject_incomplete_dict_type()?;
        if self.at_include_decl() {
            self.include_decl()
        } else {
            Ok(FieldDecl::Def(self.field_def()?))
        }
    }

    // test_err recover_incomplete_dict_type
    // x | { _ }

    /// Fail at a `_`. As `{ _ : <type> }` and `{ _ | <type> }` are parsed by [Self::dict_type], a
    /// record starting with `_` is an incomplete dictionary type: the error is about what follows
    /// the `_`.
    fn reject_incomplete_dict_type(&mut self) -> ParseResult<()> {
        if self.nth_at(0, T![_]) {
            self.bump(T![_]);
            self.expecting([T![:], T![|]]);
            return Err(self.unexpected());
        }
        Ok(())
    }

    /// ```text
    /// include_decl = "include" "[" extended_ident,* "]"
    ///              | "include" extended_ident field_annot(fixed_type)
    /// ```
    fn include_decl(&mut self) -> ParseResult<FieldDecl<'ast>> {
        self.bump(T![include]);

        if self.nth_at(0, T!['[']) {
            let idents = self.delimited(T!['['], T![']'], |p| {
                p.parse_list(ListSpec::INCLUDES, Self::extended_ident)
            })?;

            let include = |ident| Include {
                ident,
                metadata: FieldMetadata::default(),
            };
            return Ok(FieldDecl::IncludeList(
                idents.into_iter().map(include).collect(),
            ));
        }

        let ident = self.extended_ident()?;
        // We use a fixed type here: a record literal with an include expression will never be
        // interpreted as a record type, so we can fix its annotation right away.
        let metadata = self.field_annot(Self::fixed_type)?;
        Ok(FieldDecl::Include(Include { ident, metadata }))
    }

    /// Whether the input starts with an `include` declaration. Otherwise, `include` is the name of
    /// a field.
    fn at_include_decl(&mut self) -> bool {
        self.at(T![include]) && (self.nth_at(1, T!['[']) || self.nth_at(1, EXTENDED_IDENT))
    }

    /// `field_def = field_path field_annot(typ) ("=" term)?`
    fn field_def(&mut self) -> ParseResult<FieldDef<'ast>> {
        let start = self.start();
        let path = self.field_path()?;
        // This is the only place where we don't fix the type variables of an annotation right
        // away: the record might be a record type.
        let metadata = self.field_annot(Self::typ)?;
        let value = self.after(T![=], |p| Ok(p.term()))?;

        Ok(FieldDef {
            path: self.alloc.alloc_many(path),
            metadata,
            value,
            pos: self.pos_from(start),
            #[cfg(feature = "incremental-experimental")]
            semantic_hash: Default::default(),
        })
    }

    /// `field_path = field_path_elem ("." field_path_elem)*`
    ///
    /// A missing element after a `.` is reported, and becomes an error node.
    fn field_path(&mut self) -> ParseResult<Vec<FieldPathElem<'ast>>> {
        let mut path = vec![self.field_path_elem()?];

        while self.at(T![.]) {
            let dot_start = self.start();
            self.bump(T![.]);

            if self.at(STRING_START) || self.at(EXTENDED_IDENT) {
                path.push(self.field_path_elem()?);
            } else {
                // test_err recover_missing_field_path_elem
                // { a.b. = 1, c = 2 }
                path.push(FieldPathElem::Expr(self.report_missing_field(dot_start)));
                break;
            }
        }

        Ok(path)
    }

    /// ```text
    /// field_path_elem = string
    ///                 | extended_ident
    /// ```
    fn field_path_elem(&mut self) -> ParseResult<FieldPathElem<'ast>> {
        if self.at(STRING_START) {
            Ok(FieldPathElem::expr(self.string()?))
        } else {
            Ok(FieldPathElem::Ident(self.extended_ident()?))
        }
    }

    /// `static_field_path = field_path`, without interpolation.
    pub(super) fn static_field_path(&mut self) -> ParseResult<Vec<LocIdent>> {
        let start = self.start();
        let path = self.field_path()?;

        path.into_iter()
            .map(|elem| match elem {
                FieldPathElem::Ident(ident) => Ok(ident),
                FieldPathElem::Expr(Ast {
                    node: Node::ParseError(error),
                    ..
                }) => Err((*error).clone()),
                // `FieldPathElem::expr` already turns static strings into identifiers: this is
                // actual interpolation.
                FieldPathElem::Expr(expr) => Err(ParseError::InterpolationInStaticPath {
                    input: String::new(),
                    path_elem_span: expr.pos.into_opt().unwrap_or_else(|| self.span_from(start)),
                }),
            })
            .collect()
    }
}
