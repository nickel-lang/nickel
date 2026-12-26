//! A hand-written recursive descent parser for Nickel.
//!
//! # Structure
//!
//! Grammar productions are given as comments attached to functions that implement the production.
//! The productions are split across multiple files:
//!
//! - [entry_points]: the public parsers, for a term, a type, etc
//! - [terminal]: identifiers, numbers and booleans
//! - [string]: strings and enum tags
//! - [operator]: infix operators, with their precedence and associativity
//! - [record]: record literals (terms and types) and field paths
//! - [annot]: type, contract and metadata annotations
//! - [pattern]: the syntax of patterns
//! - [term]: the syntax of terms
//! - [typ]: the syntax of types
//!
//! The engine:
//!
//! - this module: parser state, functions to look ahead and consume tokens
//! - [combinator]: delimiters, optional parts, positions and conversions of uniterms
//! - [list]: comma-separated lists, with a table of those that may be empty
//! - [recovery]: error reporting and recovery
//! - [expected]: the description of expected tokens in error messages
//! - [token_source]: lookahead over the lexer
//! - [token]: token kinds, and the token sets of the grammar
//! - [primop]: the table of primitive operators
//!
//! Building ASTs that takes more than a constructor is done by functions of [crate::utils].
//!
//! # Grammar
//!
//! A function named by a bare noun implements the rule of the grammar of the same name. The rules
//! have one line per alternative and use the following notation:
//!
//! | Notation         | Meaning                                                                 |
//! |------------------|-------------------------------------------------------------------------|
//! | `"let"`          | a keyword or punctuation token                                          |
//! | `IDENT`          | a token with data, or a token of a set defined in `token`               |
//! | `term`           | another rule                                                            |
//! | `a b`, `a \| b`  | `a` followed by `b`, `a` or `b`                                         |
//! | `a?`, `a*`, `a+` | `a` zero or one time, any number of times, at least once                |
//! | `a{n}`           | `a` exactly `n` times                                                   |
//! | `a,*`, `a,+`     | a comma-separated list of `a`, trailing comma allowed                   |
//!
//! # Conventions
//!
//! - **Writing tokens.** Keyword and punctuation tokens are written as they are spelled, with the
//!   `T!` macro (`T![let]`, `T![=>]`, `T!['{']`).
//! - **Looking ahead.** There are three ways of looking at the next tokens:
//!   - `at(set)` asks whether the grammar accepts the current token here. The tokens of `set`
//!     are listed as expected if it turns out that nothing accepts the current token.
//!   - `nth_at(n, set)` checks the `n`-th next token, without listing anything as expected. It
//!     helps to choose between alternatives, or to look for something that shouldn't be suggested
//!     to the user.
//!   - `match self.peek()` dispatches between the alternatives of a rule.
//! - **Consuming tokens.** `bump(set)` consumes a token known to be there: a rule that starts with
//!   `bump` must only be called at one of these tokens. `expect(kind)` fails if the token is
//!   missing, and `eat(kind)` consumes it only if it's there.
//!
//! # Error recovery
//!
//! An error propagates up to the nearest *recovery point*: a term (`Parser::term`), a
//! parenthesized term, a record field, a match branch or a row of an enum type. The recovery point
//! records the error, skips the rest of the broken construct (see `Parser::synchronize`) and puts
//! an error node in its place (or drops the construct, for match branches and enum rows). The
//! error node spans what was consumed.
//!
//! Errors found after a construct has been parsed successfully, such as an invalid contract or a
//! duplicate field, don't need any skipping: they are reported, and the construct is replaced by
//! an error node (or kept, when it's still meaningful, as for duplicate fields in a pattern).
//!
//! Missing keywords and closing delimiters (`in`, `then`, `=>`, `)`, ...) are reported but
//! don't fail: the parser continues as if they were present. The parser keeps a stack of the
//! terminators that the enclosing constructs are waiting for (closing delimiters, and keywords
//! such as the `in` of a let-binding), so that skipping stops at a terminator of an enclosing
//! construct, but skips stray ones.
//!
//! Only the first syntax error at a given position is reported, because when a token is unexpected,
//! all the constructs that end there tend to complain. This also silences the errors after a
//! lexical error, which are all at the same position.
//!
//! # Nesting
//!
//! The parser recurses on nested constructs, and allocates more stack when needed (see
//! `Parser::with_recursion`). A rule that adds a new way to recurse must take part in this, and be
//! added to `parser/tests/nesting.rs`.
//!
//! # Positions
//!
//! Positions are attached in very specific places, inherited from the previous LALRPOP-based
//! grammar (mostly when a sub-expression is converted from a uniterm to a term or a type):
//! a function that "wraps" a child with a position records the start of the child's first token
//! before parsing it, and uses the end of the last consumed token (`Parser::prev_end`) afterwards.

mod annot;
mod combinator;
mod entry_points;
mod expected;
mod list;
mod operator;
mod pattern;
mod primop;
mod record;
mod recovery;
mod string;
mod term;
mod terminal;
mod token;
mod token_source;
mod typ;

pub use entry_points::{
    CliFieldAssignmentParser, ErrorTolerantParser, ExtendedTerm, ExtendedTermParser,
    FixedTypeParser, FullyErrorTolerantParser, StaticFieldPathParser, TermParser,
};

use crate::{ast::AstAlloc, error::ParseError, files::FileId, lexer::Token, utils::mk_span};

use expected::describe_expected;
use token::{TokenKind, TokenSet};
use token_source::{Lexeme, Lexer, TokenSource};

/// The result of a parsing function that may fail. The error hasn't been reported yet: propagate it
/// with `?`, up to a recovery point (see [Parser::recovering]).
type ParseResult<T> = Result<T, ParseError>;

/// Parser state.
struct Parser<'input, 'ast, 'a> {
    alloc: &'ast AstAlloc,
    file_id: FileId,
    tokens: TokenSource<'input, 'a>,
    /// The counter used to give unique identifiers to type wildcards `_`.
    next_wildcard_id: usize,
    /// The errors reported so far.
    errors: Vec<ParseError>,
    /// The position of the current token when the last syntax error was reported. Used to report
    /// only one error per position.
    last_error_at: Option<usize>,
    /// The kinds of tokens that the parser would have accepted at the current position, as recorded
    /// by [Self::expecting]. Reset when a token is consumed.
    expected: TokenSet,
    /// The terminators that the enclosing constructs are waiting for, innermost last: the
    /// closing delimiters of delimited constructs (records, arrays, ...), and keywords such as
    /// the `in` of a let-binding.
    delims: Vec<TokenKind>,
}

impl<'input, 'ast, 'a> Parser<'input, 'ast, 'a> {
    /// Create a parser at the start of `lexer`'s tokens. Positions refer to `file_id`.
    fn new(alloc: &'ast AstAlloc, file_id: FileId, lexer: &'a mut Lexer<'a, 'input>) -> Self {
        Parser {
            alloc,
            file_id,
            tokens: TokenSource::new(lexer),
            next_wildcard_id: 0,
            errors: Vec::new(),
            last_error_at: None,
            expected: TokenSet::default(),
            delims: Vec::new(),
        }
    }

    // Lookahead

    /// Whether the grammar accepts the current token here, as one of the given kinds. For error
    /// messages, records the kinds as expected at the current position. Use [Self::nth_at] to look
    /// ahead without recording anything.
    fn at(&mut self, set: impl Into<TokenSet>) -> bool {
        let set = set.into();
        self.expecting(set);
        self.nth_at(0, set)
    }

    /// Whether the `n`-th next token is of one of the given kinds. Contrary to [Self::at], this
    /// doesn't record them as expected.
    fn nth_at(&mut self, n: usize, set: impl Into<TokenSet>) -> bool {
        set.into().contains(self.tokens.nth(n))
    }

    /// The kind of the current token.
    fn peek(&mut self) -> TokenKind {
        self.tokens.nth(0)
    }

    /// Record token kinds as expected at the current position, for error messages.
    fn expecting(&mut self, set: impl Into<TokenSet>) {
        self.expected = self.expected.union(set.into());
    }

    // Consuming tokens

    /// Consume the current token, which is known to be of one of the given kinds, and return it.
    /// Use [Self::expect] instead if the token may be of another kind.
    ///
    /// # Panics
    ///
    /// Panics if the current token isn't of one of the given kinds (in debug builds).
    fn bump(&mut self, set: impl Into<TokenSet>) -> Token<'input> {
        debug_assert!(
            self.nth_at(0, set),
            "bump() called on an unexpected token: {:?}",
            self.peek()
        );
        self.bump_any()
    }

    /// Consume the current token, whatever its kind, and return it.
    ///
    /// # Panics
    ///
    /// Panics at the end of the input or on a lexical error.
    fn bump_any(&mut self) -> Token<'input> {
        self.expected = TokenSet::default();
        self.tokens.bump()
    }

    /// Panic because the current token is one that the caller of a rule should have ruled out. Use
    /// this for the last arm of a `match self.peek()` whose other arms cover all the valid tokens.
    #[track_caller]
    fn unreachable_token(&mut self) -> ! {
        unreachable!("rule called on an unexpected token: {:?}", self.peek())
    }

    /// Consume the current token and return `true` if it is of the given kind.
    ///
    /// Use this for optional tokens, and [Self::expect] for mandatory ones. As with [Self::at],
    /// error messages list `kind` as expected if nothing else accepts the current token.
    fn eat(&mut self, kind: TokenKind) -> bool {
        let found = self.at(kind);
        if found {
            self.bump(kind);
        }
        found
    }

    /// Consume the current token and return it if it is of the given kind. Otherwise, fail without
    /// consuming it.
    fn expect(&mut self, kind: TokenKind) -> ParseResult<Token<'input>> {
        if self.at(kind) {
            Ok(self.bump(kind))
        } else {
            Err(self.unexpected())
        }
    }

    /// Build the error for an unexpected current token, listing the kinds recorded as expected.
    /// This doesn't report it (see [Self::report_unexpected]).
    fn unexpected(&mut self) -> ParseError {
        let expected = describe_expected(self.expected);

        match self.tokens.current() {
            None => ParseError::UnexpectedEOF(self.file_id, expected),
            Some(Lexeme {
                token: Err(error), ..
            }) => ParseError::from_lexical(error.clone(), self.file_id),
            Some(lexeme) => ParseError::UnexpectedToken(
                mk_span(self.file_id, lexeme.start, lexeme.end),
                expected,
            ),
        }
    }

    // Offsets

    /// The start offset of the current token. At the end of the input, the end of the last
    /// consumed token.
    fn start(&mut self) -> usize {
        self.tokens.start()
    }

    /// The end offset of the last consumed token.
    fn prev_end(&self) -> usize {
        self.tokens.prev_end()
    }
}
