//! Error recovery: reporting errors, and finding where to resume parsing after an error. See the
//! documentation of the parent module for an overview.

use super::{
    ParseResult, Parser,
    token::{T, TokenKind},
};

use crate::{
    ast::{Ast, Node},
    error::ParseError,
    position::TermPos,
    utils::mk_pos,
};

impl<'ast> Parser<'_, 'ast, '_> {
    /// Report a missing field name after a `.`, which was just consumed and started at
    /// `dot_start`. Returns an error node spanning the `.`, to stand for the field name.
    ///
    /// The language server relies on this representation to complete incomplete field paths: in
    /// `foo.bar.`, the error node is the field accessed on `foo.bar`, and in `{ foo.bar. }`, it's
    /// the last element of the path of a field definition.
    pub(super) fn report_missing_field(&mut self, dot_start: usize) -> Ast<'ast> {
        let error = self.unexpected();
        self.report(error.clone());

        self.alloc
            .parse_error(error)
            .spanned(mk_pos(self.file_id, dot_start, self.prev_end()))
    }

    /// Report an error found at the current position. The error is dropped if an error has
    /// already been reported at this position.
    pub(super) fn report(&mut self, error: ParseError) {
        let at = self.start();

        // The lexer stops at a lexical error, so all the errors reported after a lexical error
        // are at the same position, and are dropped.
        if self.last_error_at == Some(at) {
            return;
        }

        self.last_error_at = Some(at);
        self.errors.push(error);
    }

    /// Report that the current token is unexpected (see [Self::report]).
    pub(super) fn report_unexpected(&mut self) {
        let error = self.unexpected();
        self.report(error);
    }

    /// Consume the current token if it is of the given kind. Otherwise, report an error and
    /// continue as if the token was there.
    pub(super) fn expect_or_insert(&mut self, kind: TokenKind) {
        if !self.eat(kind) {
            self.report_unexpected();
        }
    }

    /// Report an error found after parsing a construct successfully, such as an invalid
    /// contract or a duplicate field. Contrary to syntax errors, these errors are always
    /// reported.
    pub(super) fn report_semantic(&mut self, error: ParseError) {
        self.errors.push(error);
    }

    /// Report a semantic error (see [Self::report_semantic]) and return an error node with the
    /// given position, to stand for the invalid construct.
    pub(super) fn semantic_error(&mut self, error: ParseError, pos: TermPos) -> Ast<'ast> {
        self.report_semantic(error.clone());
        self.alloc.parse_error(error).spanned(pos)
    }

    /// Unwrap the result of building a node. If it failed, report the error, and return an error
    /// node.
    pub(super) fn node_or_error(&mut self, node: ParseResult<Node<'ast>>) -> Node<'ast> {
        node.unwrap_or_else(|error| self.semantic_error(error, TermPos::None).node)
    }

    /// Enter a construct terminated by `closing`: a delimited construct, whose opening delimiter
    /// has just been consumed, or a part of a construct ending with a keyword (such as the
    /// bindings of a `let`, which end with `in`).
    pub(super) fn open(&mut self, closing: TokenKind) {
        self.delims.push(closing);
    }

    /// Leave a construct entered with [Self::open] by consuming its terminator. If it's missing,
    /// report an error and continue as if it was there.
    pub(super) fn close(&mut self, closing: TokenKind) {
        let opened = self.delims.pop();
        debug_assert_eq!(opened, Some(closing));
        self.expect_or_insert(closing);
    }

    // test_err recover_stray_closing_delimiter
    // { a = 1 ), b = 2 }

    // test_err recover_skip_delimited
    // [f (1 + ) [2, 3], 4]

    // test_err recover_lexical_error
    // { a = "\q", b = 1 }

    /// Skip tokens after an error, until a token that may continue an enclosing construct: a
    /// comma, a terminator that an enclosing construct is waiting for (see [Self::open]), a
    /// semicolon in a record or an enum type, or the end of the input. Delimited constructs are
    /// skipped as a whole, and stray terminators are skipped.
    pub(super) fn synchronize(&mut self) {
        // The closing delimiters of the constructs opened while skipping.
        let mut skipped: Vec<TokenKind> = Vec::new();

        loop {
            let kind = self.peek();

            match kind {
                TokenKind::Eof | TokenKind::LexError => return,
                T!['('] => skipped.push(T![')']),
                T!['['] => skipped.push(T![']']),
                T!["[|"] => skipped.push(T!["|]"]),
                T!['{'] | TokenKind::Interpolation => skipped.push(T!['}']),
                T![')'] | T![']'] | T!["|]"] | T!['}'] => {
                    if let Some(pos) = skipped.iter().rposition(|delim| *delim == kind) {
                        skipped.truncate(pos);
                    } else if self.delims.contains(&kind) {
                        return;
                    }
                    // Otherwise, it's a stray closing delimiter.
                }
                _ if !skipped.is_empty() => (),
                T![,] => return,
                T![;] if matches!(self.delims.last(), Some(T!['}'] | T!["|]"])) => return,
                T![in] | T![then] | T![else] | T![=>] if self.delims.contains(&kind) => return,
                _ => (),
            }

            self.bump_any();
        }
    }

    /// Recover from an error at a recovery point: report the error, skip the rest of the broken
    /// construct and return an error node spanning from `start` to the last skipped token.
    /// `depth` is the depth of the delimiter stack at the recovery point.
    ///
    /// If nothing was consumed, the error node is empty, at the end of the last consumed token
    /// rather than at the next token: the enclosing construct ends there, and its span must
    /// contain the error node's.
    fn recover(&mut self, error: ParseError, start: usize, depth: usize) -> Ast<'ast> {
        self.delims.truncate(depth);
        self.report(error.clone());
        self.synchronize();

        let pos = if self.prev_end() > start {
            self.pos_from(start)
        } else {
            mk_pos(self.file_id, self.prev_end(), self.prev_end())
        };

        self.alloc.parse_error(error).spanned(pos)
    }

    /// Parse with `f` as a recovery point: on error, report it, skip the rest of the broken
    /// construct, and return an error node in place of the construct (see [Self::recover]).
    pub(super) fn recovering<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> ParseResult<T>,
    ) -> Result<T, Ast<'ast>> {
        let start = self.start();
        let depth = self.delims.len();
        f(self).map_err(|error| self.recover(error, start, depth))
    }
}
