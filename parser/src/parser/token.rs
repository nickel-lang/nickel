//! Token kinds, a compact, fieldless view of the lexer's tokens used for dispatching and lookahead,
//! and the sets of token kinds that the grammar refers to.

use super::primop::primop_syntax;
use crate::lexer::{MultiStringToken, NormalToken, StringToken, Token};

/// Define [TokenKind] from a table. Each row has the name of the kind, its spelling (for keywords
/// and punctuation) and its description in error messages. A row with a spelling also defines
/// `T![<spelling>]`, and the conversion from the lexer's token, which must have the same name.
macro_rules! token_kinds {
    ($($(#[$attr:meta])* $kind:ident $([$($spelling:tt)+])? $description:literal,)*) => {
        /// The kind of a token, without its data. The primop tokens all have the kind
        /// [TokenKind::PrimOp]. See [primop_syntax] to know which operator it is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub(super) enum TokenKind {
            $($(#[$attr])* $kind,)*
        }

        /// The kind of a keyword or punctuation token, written as it appears in the source:
        /// `T![let]`, `T![=>]`. Brackets and quotes are quoted: `T!['{']`, `T!["[|"]`.
        macro_rules! T {
            $($([$($spelling)+] => { $crate::parser::token::TokenKind::$kind };)?)*
        }

        pub(super) use T;

        impl TokenKind {
            /// All the token kinds, in declaration order.
            const ALL: &[TokenKind] = &[$(TokenKind::$kind),*];

            /// The kind of a keyword or punctuation token.
            fn of_spelled(token: &NormalToken<'_>) -> Option<TokenKind> {
                match token {
                    $($(NormalToken::$kind => Some(T![$($spelling)+]),)?)*
                    _ => None,
                }
            }

            /// A short description of the token kind, for error messages.
            pub(super) fn description(self) -> &'static str {
                match self {
                    $(TokenKind::$kind => $description,)*
                }
            }
        }
    };
}

token_kinds! {
    // Identifiers and contextual keywords (keywords that are valid identifiers)
    Identifier "identifier",
    Or [or] "`or`",
    As [as] "`as`",
    Include [include] "`include`",

    // Literals
    NumLiteral "number literal",
    RawEnumTag "enum tag",
    /// `'"`, the start of a quoted enum tag such as `'"some tag"`.
    StrEnumTagBegin "enum tag",

    // Builtin types
    Dyn [Dyn] "`Dyn`",
    Number [Number] "`Number`",
    Bool [Bool] "`Bool`",
    String [String] "`String`",
    Array [Array] "`Array`",

    // Keywords
    If [if] "`if`",
    Then [then] "`then`",
    Else [else] "`else`",
    Forall [forall] "`forall`",
    In [in] "`in`",
    Let [let] "`let`",
    Rec [rec] "`rec`",
    Match [match] "`match`",
    Null [null] "`null`",
    True [true] "`true`",
    False [false] "`false`",
    Fun [fun] "`fun`",
    Import [import] "`import`",

    // Metadata keywords
    Default [default] "`default`",
    Doc [doc] "`doc`",
    Optional [optional] "`optional`",
    Priority [priority] "`priority`",
    Force [force] "`force`",
    NotExported [not_exported] "`not_exported`",

    // Punctuation and operators
    QuestionMark [?] "`?`",
    Comma [,] "`,`",
    Semicolon [;] "`;`",
    Colon [:] "`:`",
    Equals [=] "`=`",
    NotEquals [!=] "`!=`",
    Ampersand [&] "`&`",
    Dot [.] "`.`",
    Plus [+] "`+`",
    Minus [-] "`-`",
    Times [*] "`*`",
    Div [/] "`/`",
    Percent [%] "`%`",
    DoublePlus [++] "`++`",
    DoubleEq [==] "`==`",
    At [@] "`@`",
    DoubleAnd [&&] "`&&`",
    DoublePipe [||] "`||`",
    Bang [!] "`!`",
    Ellipsis [..] "`..`",
    Pipe [|] "`|`",
    RightPipe [|>] "`|>`",
    SimpleArrow [->] "`->`",
    DoubleArrow [=>] "`=>`",
    Underscore [_] "`_`",
    LBrace ['{'] "`{`",
    RBrace ['}'] "`}`",
    LBracket ['['] "`[`",
    RBracket [']'] "`]`",
    LParen ['('] "`(`",
    RParen [')'] "`)`",
    LAngleBracket [<] "`<`",
    LessOrEq [<=] "`<=`",
    RAngleBracket [>] "`>`",
    GreaterOrEq [>=] "`>=`",
    EnumOpen ["[|"] "`[|`",
    EnumClose ["|]"] "`|]`",

    PrimOp "primitive operator",

    // Strings. The lexer emits the closing `"` of a standard string (or of a quoted enum tag) as
    // a `DoubleQuote`, whether it's in string mode or not.
    DoubleQuote ['"'] "`\"`",
    /// `m%"`
    MultiStringStart "`m%\"`",
    /// `<prefix>-s%"`
    SymbolicStringStart "symbolic string",
    /// A literal part of a string, or an escaped character.
    StrLiteral "string content",
    /// `%{` in a string (with the right number of `%` in a multiline string).
    Interpolation "`%{`",
    /// `"%` (with the right number of `%`).
    MultiStrEnd "`\"%`",

    /// A token the parser never expects, such as the reserved `%rec_force%`.
    Unexpected "unexpected token",
    /// A lexical error.
    LexError "invalid token",
    /// The end of the input.
    Eof "end of input",
}

impl TokenKind {
    /// The kind of a token.
    pub(super) fn of(token: &Token<'_>) -> TokenKind {
        match token {
            Token::Normal(token) => match token {
                NormalToken::Identifier(_) => TokenKind::Identifier,
                NormalToken::DecNumLiteral(_)
                | NormalToken::HexNumLiteral(_)
                | NormalToken::OctNumLiteral(_)
                | NormalToken::BinNumLiteral(_) => TokenKind::NumLiteral,
                NormalToken::RawEnumTag(_) => TokenKind::RawEnumTag,
                NormalToken::StrEnumTagBegin => TokenKind::StrEnumTagBegin,
                NormalToken::MultiStringStart(_) => TokenKind::MultiStringStart,
                NormalToken::SymbolicStringStart(_) => TokenKind::SymbolicStringStart,
                token => match TokenKind::of_spelled(token) {
                    Some(kind) => kind,
                    None if primop_syntax(token).is_some() => TokenKind::PrimOp,
                    None => TokenKind::Unexpected,
                },
            },
            Token::Str(StringToken::Literal(_) | StringToken::EscapedChar(_))
            | Token::MultiStr(MultiStringToken::Literal(_)) => TokenKind::StrLiteral,
            Token::Str(StringToken::Interpolation)
            | Token::MultiStr(MultiStringToken::Interpolation) => TokenKind::Interpolation,
            Token::MultiStr(MultiStringToken::End) => TokenKind::MultiStrEnd,
            // The lexer converts the other string tokens to one of the above, or to an error.
            Token::Str(_) | Token::MultiStr(_) => TokenKind::Unexpected,
        }
    }
}

/// A set of [TokenKind]s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct TokenSet(u128);

const _: () = assert!(
    (TokenKind::Eof as u8) < 128,
    "TokenSet can't represent all token kinds"
);

impl From<TokenKind> for TokenSet {
    fn from(kind: TokenKind) -> TokenSet {
        TokenSet::new(&[kind])
    }
}

impl<const N: usize> From<[TokenKind; N]> for TokenSet {
    fn from(kinds: [TokenKind; N]) -> TokenSet {
        TokenSet::new(&kinds)
    }
}

impl TokenSet {
    /// The set of the given kinds.
    pub(super) const fn new(kinds: &[TokenKind]) -> TokenSet {
        let mut bits = 0u128;
        let mut idx = 0;
        while idx < kinds.len() {
            bits |= 1 << (kinds[idx] as u8);
            idx += 1;
        }
        TokenSet(bits)
    }

    /// The kinds that are in this set, in `other`, or in both.
    pub(super) const fn union(self, other: TokenSet) -> TokenSet {
        TokenSet(self.0 | other.0)
    }

    /// Whether `kind` is in this set.
    pub(super) const fn contains(self, kind: TokenKind) -> bool {
        self.0 & (1 << (kind as u8)) != 0
    }

    /// The kinds of this set that aren't in `other`.
    pub(super) const fn difference(self, other: TokenSet) -> TokenSet {
        TokenSet(self.0 & !other.0)
    }

    /// Whether all the kinds of `other` are in this set.
    pub(super) const fn contains_all(self, other: TokenSet) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether the set has no kinds.
    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The token kinds of the set, in declaration order.
    pub(super) fn iter(self) -> impl Iterator<Item = TokenKind> {
        TokenKind::ALL
            .iter()
            .copied()
            .filter(move |kind| self.contains(*kind))
    }
}

/// Tokens that are identifiers, including contextual keywords.
pub(super) const IDENT: TokenSet =
    TokenSet::new(&[TokenKind::Identifier, T![or], T![as], T![include]]);

/// Tokens that are valid field names: identifiers and metadata keywords.
#[rustfmt::skip]
pub(super) const EXTENDED_IDENT: TokenSet = IDENT.union(TokenSet::new(&[
    T![doc], T![default], T![force], T![priority], T![optional], T![not_exported],
]));

/// Tokens that start a string (with interpolation).
#[rustfmt::skip]
pub(super) const STRING_START: TokenSet = TokenSet::new(&[
    T!['"'], TokenKind::MultiStringStart, TokenKind::SymbolicStringStart,
]);

/// Tokens that start an enum tag.
pub(super) const ENUM_TAG_START: TokenSet =
    TokenSet::new(&[TokenKind::RawEnumTag, TokenKind::StrEnumTagBegin]);

/// `true` and `false`.
pub(super) const BOOLEAN: TokenSet = TokenSet::new(&[T![true], T![false]]);

/// Builtin types without parameters.
pub(super) const BUILTIN_TYPE: TokenSet =
    TokenSet::new(&[T![Dyn], T![Number], T![Bool], T![String]]);

/// Tokens that start an atom.
#[rustfmt::skip]
pub(super) const ATOM_START: TokenSet = IDENT
    .union(STRING_START)
    .union(ENUM_TAG_START)
    .union(BOOLEAN)
    .union(BUILTIN_TYPE)
    .union(TokenSet::new(&[
        TokenKind::NumLiteral, T![null], T!['('], T!['['], T!['{'], T!["[|"], T![_],
    ]));

/// Tokens that start a term.
#[rustfmt::skip]
pub(super) const TERM_START: TokenSet = ATOM_START.union(TokenSet::new(&[
    T![-], T![!], T![let], T![fun], T![if], T![import], T![forall], T![match], T![Array],
    TokenKind::PrimOp,
]));

/// Tokens that start an annotation.
pub(super) const ANNOT_START: TokenSet = TokenSet::new(&[T![|], T![:]]);

/// Keywords that follow `|` in the metadata that only fields can have.
pub(super) const FIELD_METADATA: TokenSet = TokenSet::new(&[
    T![default],
    T![force],
    T![priority],
    T![optional],
    T![not_exported],
]);

/// Tokens that start a constant pattern.
pub(super) const CONSTANT_PATTERN_START: TokenSet = BOOLEAN.union(TokenSet::new(&[
    T![null],
    T![-],
    TokenKind::NumLiteral,
    T!['"'],
]));

/// Tokens that start a pattern.
pub(super) const PATTERN_START: TokenSet = IDENT
    .union(ENUM_TAG_START)
    .union(CONSTANT_PATTERN_START)
    .union(TokenSet::new(&[T!['{'], T!['['], T!['('], T![_]]));

/// Tokens that start the argument of an unparenthesized enum variant pattern, without an alias
/// (see the documentation of the `pattern` module).
pub(super) const ENUM_ARG_START: TokenSet =
    PATTERN_START.difference(TokenSet::new(&[T![or], T![as], T![include]]));
