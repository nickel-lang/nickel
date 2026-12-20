//! The token source: a buffer between the lexer and the parser, which provides lookahead.

use std::collections::VecDeque;

use super::token::TokenKind;
use crate::{
    error::LexicalError,
    lexer::{SpannedToken, Token},
};

/// A token with its kind and its position.
pub(super) struct Lexeme<'input> {
    pub(super) kind: TokenKind,
    pub(super) start: usize,
    pub(super) end: usize,
    /// The token, or the lexical error (if `kind` is [TokenKind::LexError]).
    pub(super) token: Result<Token<'input>, LexicalError>,
}

/// The lexer. We use a trait object, so that the parser is compiled only once whatever the
/// iterator type.
pub(super) type Lexer<'a, 'input> =
    dyn Iterator<Item = Result<SpannedToken<'input>, LexicalError>> + 'a;

/// The tokens that the parser hasn't consumed yet, with unlimited lookahead. A lexical error ends
/// the input: it's a token of kind [TokenKind::LexError], which can't be consumed.
pub(super) struct TokenSource<'input, 'a> {
    lexer: &'a mut Lexer<'a, 'input>,
    /// Set once the lexer has returned `None` or an error. We don't pull more tokens after that.
    lexer_done: bool,
    /// Tokens that have been peeked but not consumed yet.
    lookahead: VecDeque<Lexeme<'input>>,
    /// The end of the last consumed token.
    prev_end: usize,
}

impl<'input, 'a> TokenSource<'input, 'a> {
    /// Create a token source at the start of the tokens of `lexer`.
    pub(super) fn new(lexer: &'a mut Lexer<'a, 'input>) -> Self {
        TokenSource {
            lexer,
            lexer_done: false,
            lookahead: VecDeque::new(),
            prev_end: 0,
        }
    }

    /// Make sure that the lookahead buffer holds at least `n + 1` tokens, unless the input ends
    /// before.
    fn fill(&mut self, n: usize) {
        while self.lookahead.len() <= n && !self.lexer_done {
            match self.lexer.next() {
                Some(Ok((start, token, end))) => self.lookahead.push_back(Lexeme {
                    kind: TokenKind::of(&token),
                    start,
                    end,
                    token: Ok(token),
                }),
                // We don't try to lex past an error: the lexer's state (string or normal mode,
                // brace counting) may be inconsistent.
                Some(Err(error)) => {
                    self.lexer_done = true;
                    let start = lexical_error_offset(&error).max(self.prev_end);
                    self.lookahead.push_back(Lexeme {
                        kind: TokenKind::LexError,
                        start,
                        end: start,
                        token: Err(error),
                    });
                }
                None => self.lexer_done = true,
            }
        }
    }

    /// The kind of the `n`-th next token (`0` is the current token).
    pub(super) fn nth(&mut self, n: usize) -> TokenKind {
        self.fill(n);
        self.lookahead
            .get(n)
            .map_or(TokenKind::Eof, |lexeme| lexeme.kind)
    }

    /// The current token, or `None` at the end of the input.
    pub(super) fn current(&mut self) -> Option<&Lexeme<'input>> {
        self.fill(0);
        self.lookahead.front()
    }

    /// The start offset of the current token. At the end of the input, the end of the last
    /// consumed token.
    pub(super) fn start(&mut self) -> usize {
        let prev_end = self.prev_end;
        self.current().map_or(prev_end, |lexeme| lexeme.start)
    }

    /// The end offset of the last consumed token.
    pub(super) fn prev_end(&self) -> usize {
        self.prev_end
    }

    /// Consume the current token, and return it.
    ///
    /// # Panics
    ///
    /// Panics at the end of the input or on a lexical error.
    pub(super) fn bump(&mut self) -> Token<'input> {
        self.fill(0);
        let lexeme = self
            .lookahead
            .pop_front()
            .expect("bump() called at the end of the input");
        self.prev_end = lexeme.end;
        lexeme.token.expect("bump() called on a lexical error")
    }
}

/// The position of a lexical error.
fn lexical_error_offset(error: &LexicalError) -> usize {
    match error {
        LexicalError::UnmatchedCloseBrace(offset)
        | LexicalError::InvalidEscapeSequence(offset)
        | LexicalError::InvalidAsciiEscapeCode(offset) => *offset,
        LexicalError::InvalidUnicodeEscapeCode(range) | LexicalError::Generic(range) => range.start,
        LexicalError::StringDelimiterMismatch {
            closing_delimiter, ..
        } => closing_delimiter.start,
    }
}
