//! The Nickel parser, and the syntax trees it produces.
//!
//! # Parsing
//!
//! There is one parser per entry point of the grammar: [grammar::TermParser] parses a Nickel file,
//! and others parse a type, a REPL input, etc. They consume the tokens of a [lexer::Lexer],
//! allocate the AST in an [ast::AstAlloc], and are used through one of the following traits:
//!
//! - [ErrorTolerantParser], to get either an AST *or* errors (`parse_strict`), or an AST *and* the
//!   errors that the parser recovered from (`parse_tolerant`)
//! - [FullyErrorTolerantParser], to always get an AST, whatever the input
//!
//! ```
//! use nickel_lang_parser::{
//!     ErrorTolerantParser, ast::AstAlloc, files::Files, grammar::TermParser, lexer::Lexer,
//! };
//!
//! let source = "{ foo = 1 + 1 }";
//! let file_id = Files::empty().add("example.ncl", source);
//! let alloc = AstAlloc::new();
//!
//! let ast = TermParser::new().parse_strict(&alloc, file_id, Lexer::new(source));
//! assert!(ast.is_ok());
//! ```
//!
//! # Error recovery
//!
//! [grammar::TermParser] always produces an AST, even if the input is invalid. The parts that
//! couldn't be parsed are [ast::Node::ParseError] nodes, except for broken match branches and rows
//! of enum types, which are dropped. The language server relies on this to analyze incomplete
//! programs. The other parsers recover from errors inside terms in the same way, but may fail on
//! other errors.
//!
//! At most one syntax error is reported at a given position. The lexer stops at the first lexical
//! error, so no syntax error is reported after it.
//!
//! The parser doesn't limit how deeply constructs can be nested: it allocates more stack when
//! needed.
//!
//! # Modules
//!
//! The grammar and the internals of the parser are documented in private modules.
//!
//! From the source to the AST:
//!
//! - [files]: the source files
//! - [lexer]: from source code to tokens
//! - `uniterm` (private): the syntax shared by terms and types, which the parser converts to either
//!   of them
//! - `parser` (private): from tokens to an AST
//! - `utils` (private): helpers for the parser, mostly to build ASTs
//! - [error]: lexing and parsing errors
//!
//! The AST:
//!
//! - [ast]: the AST, its allocator and its pretty-printer
//! - [typ]: the structure of types, independently from their representation
//! - [identifier], [number] and [position]: the leaves of the AST, and the positions in the source
//! - [traverse] and [combine]: traits to traverse trees and to combine their parts
//!
//! The rest isn't specific to parsing, but shared with the other crates:
//!
//! - [environment]: scoped variable environments
//! - [metrics]: macros to record metrics, if the `metrics` feature is enabled

pub mod ast;
pub mod combine;
pub mod environment;
pub mod error;
pub mod files;
pub mod identifier;
pub mod lexer;
pub mod metrics;
pub mod number;
mod parser;
pub mod position;
pub mod traverse;
pub mod typ;
pub(crate) mod uniterm;
pub(crate) mod utils;

#[cfg(test)]
mod tests;

pub use parser::{ErrorTolerantParser, ExtendedTerm, FullyErrorTolerantParser};

/// The parsers for each entry point of the Nickel grammar.
pub mod grammar {
    pub use crate::parser::{
        CliFieldAssignmentParser, ExtendedTermParser, FixedTypeParser, StaticFieldPathParser,
        TermParser,
    };
}
