//! Terminals: identifiers, numbers and booleans.

use super::{
    ParseResult, Parser,
    token::{BOOLEAN, EXTENDED_IDENT, IDENT, T, TokenKind, TokenSet},
};

use crate::{
    ast::Number,
    identifier::LocIdent,
    lexer::{NormalToken, Token},
};

impl Parser<'_, '_, '_> {
    /// `ident = IDENT`
    ///
    /// An identifier, including the contextual keywords `or`, `as` and `include`.
    pub(super) fn ident(&mut self) -> ParseResult<LocIdent> {
        self.parse_ident_among(IDENT)
    }

    /// `extended_ident = EXTENDED_IDENT`
    ///
    /// An identifier, or a metadata keyword (`doc`, `default`, etc.). Metadata keywords are valid
    /// field names.
    pub(super) fn extended_ident(&mut self) -> ParseResult<LocIdent> {
        self.parse_ident_among(EXTENDED_IDENT)
    }

    /// Parse an identifier whose token is one of `accepted`, a subset of [EXTENDED_IDENT].
    fn parse_ident_among(&mut self, accepted: TokenSet) -> ParseResult<LocIdent> {
        if !self.at(accepted) {
            return Err(self.unexpected());
        }

        let start = self.start();
        let label = match self.bump(accepted) {
            Token::Normal(NormalToken::Identifier(id)) => id,
            Token::Normal(NormalToken::Or) => "or",
            Token::Normal(NormalToken::As) => "as",
            Token::Normal(NormalToken::Include) => "include",
            Token::Normal(NormalToken::Doc) => "doc",
            Token::Normal(NormalToken::Default) => "default",
            Token::Normal(NormalToken::Force) => "force",
            Token::Normal(NormalToken::Priority) => "priority",
            Token::Normal(NormalToken::Optional) => "optional",
            Token::Normal(NormalToken::NotExported) => "not_exported",
            _ => unreachable!("not an identifier"),
        };

        Ok(self.ident_from(label, start))
    }

    /// `boolean = "true" | "false"`
    pub(super) fn boolean(&mut self) -> bool {
        match self.bump(BOOLEAN) {
            Token::Normal(NormalToken::True) => true,
            Token::Normal(NormalToken::False) => false,
            _ => unreachable!("not a boolean"),
        }
    }

    /// `number_literal = NUM_LITERAL`
    pub(super) fn number_literal(&mut self) -> Number {
        match self.bump(TokenKind::NumLiteral) {
            Token::Normal(
                NormalToken::DecNumLiteral(n)
                | NormalToken::HexNumLiteral(n)
                | NormalToken::OctNumLiteral(n)
                | NormalToken::BinNumLiteral(n),
            ) => n,
            _ => unreachable!("not a number literal"),
        }
    }

    /// `signed_number = "-"? number_literal`
    pub(super) fn signed_number(&mut self) -> ParseResult<Number> {
        let negative = self.eat(T![-]);
        if !self.at(TokenKind::NumLiteral) {
            return Err(self.unexpected());
        }
        let value = self.number_literal();
        Ok(if negative { -value } else { value })
    }
}
