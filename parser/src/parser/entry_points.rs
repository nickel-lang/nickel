//! The public interface of the parser: a parser for each entry point of the grammar, and the traits
//! to use them.

use super::{
    ParseResult, Parser,
    token::{T, TokenKind},
};

use crate::{
    ast::{Ast, AstAlloc, typ::Type},
    error::{LexicalError, ParseError, ParseErrors},
    files::FileId,
    identifier::LocIdent,
    lexer::SpannedToken,
    position::RawSpan,
};

/// Either an expression or a toplevel let declaration.
///
/// Used exclusively in the REPL to allow `let` bindings without a `let` body.
pub enum ExtendedTerm<T> {
    Term(T),
    ToplevelLet(LocIdent, T),
}

/// General interface of the various specialized Nickel parsers.
///
/// `T` is the product of the parser (a term, a type, etc.).
pub trait ErrorTolerantParser<'ast, T> {
    /// Parse a value from a lexer with the given `file_id` in an error-tolerant way. Returns the
    /// value with the errors that the parser recovered from, or fails with the first error that it
    /// couldn't recover from.
    fn parse_tolerant<'input>(
        &self,
        alloc: &'ast AstAlloc,
        file_id: FileId,
        lexer: impl Iterator<Item = Result<SpannedToken<'input>, LexicalError>>,
    ) -> Result<(T, ParseErrors), ParseError>;

    /// Parse a value from a lexer with the given `file_id`, failing if there is any error.
    /// Returns all the errors that the parser recovered from, or only the one that it couldn't
    /// recover from.
    fn parse_strict<'input>(
        &self,
        alloc: &'ast AstAlloc,
        file_id: FileId,
        lexer: impl Iterator<Item = Result<SpannedToken<'input>, LexicalError>>,
    ) -> Result<T, ParseErrors> {
        match self.parse_tolerant(alloc, file_id, lexer) {
            Ok((value, errors)) if errors.no_errors() => Ok(value),
            Ok((_, errors)) => Err(errors),
            Err(error) => Err(error.into()),
        }
    }
}

/// Additional capabilities for parsers that return `Ast`, offering an error-tolerant interface that
/// is actually infallible.
///
/// [ErrorTolerantParser::parse_tolerant] is fallible, because some entry points (such as types or
/// field paths) can't recover from every error. Terms are always recovered from, but in case of
/// failure, we could still produce an AST with one node spanning the full file, this node being
/// the error.
///
/// This is precisely what does [FullyErrorTolerantParser], which wraps [ErrorTolerantParser] when
/// `T` is `Ast<'ast>`.
pub trait FullyErrorTolerantParser<'ast, T> {
    /// Parse a value from a lexer with the given `file_id` in an error-tolerant way.
    ///
    /// When the parser fails without being able to produce a proper AST, we need to construct the
    /// root as the error node. Since this isn't easy to reverse-engineer the whole span of the
    /// original file from the lexer, we take it as an explicit argument.
    fn parse_fully_tolerant<'input>(
        &self,
        alloc: &'ast AstAlloc,
        file_id: FileId,
        lexer: impl Iterator<Item = Result<SpannedToken<'input>, LexicalError>>,
        full_span: RawSpan,
    ) -> (T, ParseErrors);
}

impl<'ast, P> FullyErrorTolerantParser<'ast, Ast<'ast>> for P
where
    P: ErrorTolerantParser<'ast, Ast<'ast>>,
{
    fn parse_fully_tolerant<'input>(
        &self,
        alloc: &'ast AstAlloc,
        file_id: FileId,
        lexer: impl Iterator<Item = Result<SpannedToken<'input>, LexicalError>>,
        full_span: RawSpan,
    ) -> (Ast<'ast>, ParseErrors) {
        match self.parse_tolerant(alloc, file_id, lexer) {
            Ok((ast, e)) => (ast, e),
            Err(e) => {
                let ast = alloc.parse_error(e.clone()).spanned(full_span.into());
                (ast, e.into())
            }
        }
    }
}

/// An entry point of the grammar, which produces a `T`. Implementing this trait provides the
/// implementation of [ErrorTolerantParser].
trait EntryPoint<'ast, T> {
    /// Parse the whole input. Errors that were recovered from are left in `p`.
    fn parse(p: &mut Parser<'_, 'ast, '_>) -> ParseResult<T>;
}

impl<'ast, T, P: EntryPoint<'ast, T>> ErrorTolerantParser<'ast, T> for P {
    fn parse_tolerant<'input>(
        &self,
        alloc: &'ast AstAlloc,
        file_id: FileId,
        mut lexer: impl Iterator<Item = Result<SpannedToken<'input>, LexicalError>>,
    ) -> Result<(T, ParseErrors), ParseError> {
        let mut parser = Parser::new(alloc, file_id, &mut lexer);
        let value = P::parse(&mut parser)?;
        Ok((value, ParseErrors::new(parser.errors)))
    }
}

/// Parses a Nickel term (the content of a Nickel file).
#[derive(Clone, Copy, Debug, Default)]
pub struct TermParser;

impl TermParser {
    pub fn new() -> Self {
        TermParser
    }
}

impl<'ast> EntryPoint<'ast, Ast<'ast>> for TermParser {
    /// This never fails: the remaining input after the term (if any) is reported as an error and
    /// ignored.
    fn parse(p: &mut Parser<'_, 'ast, '_>) -> ParseResult<Ast<'ast>> {
        let term = p.term();
        if !p.at(TokenKind::Eof) {
            p.report_unexpected();
        }
        Ok(term)
    }
}

/// Parses a REPL input: a term or a top-level let-binding without `in`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtendedTermParser;

impl ExtendedTermParser {
    pub fn new() -> Self {
        ExtendedTermParser
    }
}

impl<'ast> EntryPoint<'ast, ExtendedTerm<Ast<'ast>>> for ExtendedTermParser {
    fn parse(p: &mut Parser<'_, 'ast, '_>) -> ParseResult<ExtendedTerm<Ast<'ast>>> {
        let term = p.extended_term();
        p.expect_eof()?;
        Ok(term)
    }
}

/// Parses a type, fixing its type variables (see `FixTypeVars` in the `uniterm` module).
#[derive(Clone, Copy, Debug, Default)]
pub struct FixedTypeParser;

impl FixedTypeParser {
    pub fn new() -> Self {
        FixedTypeParser
    }
}

impl<'ast> EntryPoint<'ast, Type<'ast>> for FixedTypeParser {
    fn parse(p: &mut Parser<'_, 'ast, '_>) -> ParseResult<Type<'ast>> {
        let typ = p.fixed_type()?;
        p.expect_eof()?;
        Ok(typ)
    }
}

/// Parses a field path without interpolation, such as `foo.bar."baz qux"`.
#[derive(Clone, Copy, Debug, Default)]
pub struct StaticFieldPathParser;

impl StaticFieldPathParser {
    pub fn new() -> Self {
        StaticFieldPathParser
    }
}

impl<'ast> EntryPoint<'ast, Vec<LocIdent>> for StaticFieldPathParser {
    fn parse(p: &mut Parser<'_, 'ast, '_>) -> ParseResult<Vec<LocIdent>> {
        let path = p.static_field_path()?;
        p.expect_eof()?;
        Ok(path)
    }
}

/// Parses a field assignment given on the command line, such as `foo.bar=1 + 1`. Returns the
/// path, the value and the span of the value.
#[derive(Clone, Copy, Debug, Default)]
pub struct CliFieldAssignmentParser;

impl CliFieldAssignmentParser {
    pub fn new() -> Self {
        CliFieldAssignmentParser
    }
}

impl<'ast> EntryPoint<'ast, (Vec<LocIdent>, Ast<'ast>, RawSpan)> for CliFieldAssignmentParser {
    /// `static_field_path "=" term`
    fn parse(p: &mut Parser<'_, 'ast, '_>) -> ParseResult<(Vec<LocIdent>, Ast<'ast>, RawSpan)> {
        let path = p.static_field_path()?;
        p.expect(T![=])?;
        let start = p.start();
        let value = p.term();
        p.expect_eof()?;
        Ok((path, value, p.span_from(start)))
    }
}

impl Parser<'_, '_, '_> {
    /// Check that the whole input was parsed.
    fn expect_eof(&mut self) -> ParseResult<()> {
        if self.at(TokenKind::Eof) {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }
}
