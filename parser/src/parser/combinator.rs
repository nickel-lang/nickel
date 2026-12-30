//! Combinators, which take care of the bookkeeping shared by many rules, so that parsing
//! functions read like the rules they implement. See also [super::list] and
//! [Parser::recovering].

use std::convert::Infallible;

use super::{ParseResult, Parser, token::TokenKind};

use crate::{
    ast::{
        Ast, TryConvert,
        typ::{Type, TypeUnr},
    },
    identifier::{Ident, LocIdent},
    position::{RawSpan, TermPos},
    typ::TypeF,
    uniterm::UniTerm,
    utils::{ensure_stack, mk_pos, mk_span},
};

impl<'ast> Parser<'_, 'ast, '_> {
    // ---------------------------------------------------------------------------------------
    // Recursion
    // ---------------------------------------------------------------------------------------

    /// Run `f`, on a new stack if the current one is almost full, so that deeply nested input
    /// doesn't overflow it (see [ensure_stack]).
    ///
    /// Every cycle of the grammar must go through this function. It's called by
    /// [Self::delimited], by [Self::term], for the operands of operators and for the body of a
    /// `forall`, which is enough: the other rules that recurse do it through one of those.
    pub(super) fn with_recursion<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        ensure_stack(|| f(self))
    }

    // ---------------------------------------------------------------------------------------
    // Delimiters and optional parts
    // ---------------------------------------------------------------------------------------

    /// Parse `opening f closing`. Fails if `opening` is missing or if `f` fails. A missing
    /// `closing` is only reported (see [Self::terminated]).
    pub(super) fn delimited<T>(
        &mut self,
        opening: TokenKind,
        closing: TokenKind,
        f: impl FnOnce(&mut Self) -> ParseResult<T>,
    ) -> ParseResult<T> {
        self.expect(opening)?;
        self.with_recursion(|p| p.terminated(closing, f))
    }

    /// Parse `f terminator`, for a construct that ends with a closing delimiter or a keyword, such
    /// as the condition of an `if`, which ends with `then`. Error recovery inside `f` stops at the
    /// terminator. A missing terminator is reported, and parsing continues as if it was there.
    ///
    /// This only fails if `f` does, hence the generic error: see [Self::parse_term_until].
    pub(super) fn terminated<T, E>(
        &mut self,
        terminator: TokenKind,
        f: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        self.open(terminator);
        let result = f(self)?;
        self.close(terminator);
        Ok(result)
    }

    /// Parse `term terminator` (see [Self::terminated]).
    pub(super) fn parse_term_until(&mut self, terminator: TokenKind) -> Ast<'ast> {
        let Ok(term) = self.terminated(terminator, |p| Ok::<_, Infallible>(p.term()));
        term
    }

    /// Parse `(token f)?`: if the current token is `token`, consume it and parse with `f`.
    /// Otherwise, return `None`.
    pub(super) fn after<T>(
        &mut self,
        token: TokenKind,
        f: impl FnOnce(&mut Self) -> ParseResult<T>,
    ) -> ParseResult<Option<T>> {
        if self.eat(token) {
            f(self).map(Some)
        } else {
            Ok(None)
        }
    }

    // ---------------------------------------------------------------------------------------
    // Positions
    // ---------------------------------------------------------------------------------------

    /// Parse with `f`, and return the result with its position, from the current token to the
    /// last consumed one.
    pub(super) fn spanned<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> ParseResult<T>,
    ) -> ParseResult<(T, TermPos)> {
        let start = self.start();
        let result = f(self)?;
        Ok((result, self.pos_from(start)))
    }

    /// Parse with `f`, and give the result its position (see [Self::spanned]).
    pub(super) fn spanned_type(
        &mut self,
        f: impl FnOnce(&mut Self) -> ParseResult<TypeUnr<'ast>>,
    ) -> ParseResult<Type<'ast>> {
        let (typ, pos) = self.spanned(f)?;
        Ok(Type { typ, pos })
    }

    /// The position from `start` to the end of the last consumed token.
    pub(super) fn pos_from(&self, start: usize) -> TermPos {
        mk_pos(self.file_id, start, self.prev_end())
    }

    /// The span from `start` to the end of the last consumed token.
    pub(super) fn span_from(&self, start: usize) -> RawSpan {
        mk_span(self.file_id, start, self.prev_end())
    }

    /// An identifier spanning from `start` to the end of the last consumed token.
    pub(super) fn ident_from(&self, label: &str, start: usize) -> LocIdent {
        Ident::new(label).spanned(self.pos_from(start))
    }

    // ---------------------------------------------------------------------------------------
    // Conversions of uniterms
    // ---------------------------------------------------------------------------------------

    /// Parse a uniterm with `f`, and convert it to a term (see [Self::convert_to_term]).
    pub(super) fn as_term(
        &mut self,
        f: impl FnOnce(&mut Self) -> ParseResult<UniTerm<'ast>>,
    ) -> ParseResult<Ast<'ast>> {
        let start = self.start();
        let ut = f(self)?;
        Ok(self.convert_to_term(ut, start))
    }

    /// Parse a uniterm with `f`, and convert it to a type (see [Self::convert_to_type]).
    pub(super) fn as_type(
        &mut self,
        f: impl FnOnce(&mut Self) -> ParseResult<UniTerm<'ast>>,
    ) -> ParseResult<Type<'ast>> {
        let start = self.start();
        let ut = f(self)?;
        Ok(self.convert_to_type(ut, start))
    }

    // test_err recover_invalid_contract
    // { a = 1 | 2, b = 3 }

    /// Convert a uniterm that started at `start` to a term, after setting its position to span
    /// from `start` to the last consumed token.
    ///
    /// If the conversion fails, the error is reported and the term is an error node.
    pub(super) fn convert_to_term(&mut self, ut: UniTerm<'ast>, start: usize) -> Ast<'ast> {
        self.convert_to_term_at(ut, self.pos_from(start))
    }

    /// Same as [Self::convert_to_term], but with an explicit position.
    pub(super) fn convert_to_term_at(&mut self, ut: UniTerm<'ast>, pos: TermPos) -> Ast<'ast> {
        Ast::try_convert(self.alloc, ut.with_pos(pos))
            .unwrap_or_else(|error| self.semantic_error(error, pos))
    }

    /// Same as [Self::convert_to_term], but convert to a type.
    ///
    /// If the conversion fails, the error is reported and the type is a contract whose term is an
    /// error node.
    pub(super) fn convert_to_type(&mut self, ut: UniTerm<'ast>, start: usize) -> Type<'ast> {
        let pos = self.pos_from(start);

        Type::try_convert(self.alloc, ut.with_pos(pos)).unwrap_or_else(|error| {
            let error = self.semantic_error(error, pos);

            Type {
                typ: TypeF::Contract(self.alloc.alloc(error)),
                pos,
            }
        })
    }
}
