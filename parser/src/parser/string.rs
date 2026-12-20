//! Strings, static strings and enum tags.

use super::{
    ParseResult, Parser,
    token::{ENUM_TAG_START, STRING_START, T, TokenKind},
};

use crate::{
    ast::{Ast, Node, StringChunk},
    identifier::LocIdent,
    lexer::{MultiStringToken, NormalToken, StringToken, Token},
    utils::{mk_symbolic_string, strip_indent},
};

impl<'ast> Parser<'_, 'ast, '_> {
    /// `string = string_chunks`, with its position.
    pub(super) fn string(&mut self) -> ParseResult<Ast<'ast>> {
        let (node, pos) = self.spanned(Self::string_chunks)?;
        Ok(node.spanned(pos))
    }

    /// ```text
    /// string_chunks = "\"" string_chunk* "\""
    ///               | "m%\"" string_chunk* "\"%"
    ///               | SYMBOLIC_STRING_START string_chunk* "\"%"
    /// string_chunk  = chunk_literal
    ///               | "%{" term "}"
    /// ```
    ///
    /// Symbolic strings (`<prefix>-s%"..."%`) are desugared to a record.
    fn string_chunks(&mut self) -> ParseResult<Node<'ast>> {
        let (end, symbolic_prefix) = match self.bump(STRING_START) {
            Token::Normal(NormalToken::DoubleQuote) => (T!['"'], None),
            Token::Normal(NormalToken::MultiStringStart(_)) => (TokenKind::MultiStrEnd, None),
            Token::Normal(NormalToken::SymbolicStringStart(start)) => {
                (TokenKind::MultiStrEnd, Some(start.prefix))
            }
            _ => unreachable!("not the start of a string"),
        };

        let mut chunks: Vec<StringChunk<Ast<'ast>>> = Vec::new();

        while !self.eat(end) {
            match self.peek() {
                TokenKind::StrLiteral => chunks.push(StringChunk::Literal(self.chunk_literal())),
                // test_err recover_interpolation
                // "a %{ 1 + } b"
                TokenKind::Interpolation => {
                    self.bump(TokenKind::Interpolation);
                    chunks.push(StringChunk::Expr(self.parse_term_until(T!['}']), 0));
                }
                _ => return Err(self.unexpected()),
            }
        }

        if end == TokenKind::MultiStrEnd {
            strip_indent(&mut chunks);
        }

        Ok(match symbolic_prefix {
            Some(prefix) => mk_symbolic_string(self.alloc, prefix, chunks),
            None => self.alloc.string_chunks(chunks),
        })
    }

    /// `chunk_literal = STR_LITERAL*`
    ///
    /// The literal parts of a string and its escaped characters, fused.
    fn chunk_literal(&mut self) -> String {
        let mut literal = String::new();

        // This isn't `at`, because "expected string content" wouldn't be a helpful suggestion.
        while self.nth_at(0, TokenKind::StrLiteral) {
            match self.bump(TokenKind::StrLiteral) {
                Token::Str(StringToken::Literal(s))
                | Token::MultiStr(MultiStringToken::Literal(s)) => literal.push_str(&s),
                Token::Str(StringToken::EscapedChar(c)) => literal.push(c),
                _ => unreachable!("not a string literal"),
            }
        }

        literal
    }

    /// `standard_static_string = "\"" chunk_literal "\""`
    ///
    /// A standard string without interpolation.
    pub(super) fn standard_static_string(&mut self) -> ParseResult<String> {
        self.expect(T!['"'])?;
        let literal = self.chunk_literal();
        self.expect(T!['"'])?;
        Ok(literal)
    }

    /// ```text
    /// static_string = standard_static_string
    ///               | "m%\"" chunk_literal "\"%"
    /// ```
    ///
    /// A standard or multiline string without interpolation.
    pub(super) fn static_string(&mut self) -> ParseResult<String> {
        if self.at(T!['"']) {
            return self.standard_static_string();
        }

        self.expect(TokenKind::MultiStringStart)?;
        let literal = self.chunk_literal();
        self.expect(TokenKind::MultiStrEnd)?;

        let mut chunks = vec![StringChunk::<Ast<'ast>>::Literal(literal)];
        strip_indent(&mut chunks);

        match chunks.pop() {
            Some(StringChunk::Literal(s)) => Ok(s),
            _ => unreachable!("strip_indent preserves the shape of the chunks"),
        }
    }

    /// ```text
    /// enum_tag = RAW_ENUM_TAG
    ///          | "'\"" chunk_literal "\""
    /// ```
    ///
    /// Enum tags (`'foo` or `'"foo bar"`) don't have a position.
    pub(super) fn enum_tag(&mut self) -> ParseResult<LocIdent> {
        if !self.at(ENUM_TAG_START) {
            return Err(self.unexpected());
        }

        if let Token::Normal(NormalToken::RawEnumTag(tag)) = self.bump(ENUM_TAG_START) {
            return Ok(tag.into());
        }

        let literal = self.chunk_literal();
        self.expect(T!['"'])?;
        Ok(literal.into())
    }
}
