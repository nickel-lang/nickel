//! The description of expected tokens in error messages.

use super::{
    operator::INFIX_OPERATOR,
    token::{
        ATOM_START, EXTENDED_IDENT, IDENT, PATTERN_START, STRING_START, T, TERM_START, TokenSet,
    },
};

/// Describe a set of expected tokens for an error message, as a list of tokens and categories
/// (such as `expression`).
pub(super) fn describe_expected(mut set: TokenSet) -> Vec<String> {
    /// Tokens that continue an expression: application arguments, operators, field accesses and
    /// annotations.
    const CONTINUATION: TokenSet =
        ATOM_START
            .union(INFIX_OPERATOR)
            .union(TokenSet::new(&[T![.], T![|], T![:]]));

    let mut result = Vec::new();

    if set.contains_all(TERM_START) {
        result.push("expression");
        set = set.difference(TERM_START);
    } else if set.contains_all(ATOM_START) {
        // We are right after an expression, which could have been continued in many ways. If
        // something else was expected, such as a closing delimiter or a keyword, it's more
        // informative.
        let rest = set.difference(CONTINUATION);

        if rest.is_empty() {
            result.push("expression");
        }

        set = rest;
    }

    for (category, tokens, described) in [
        ("pattern", PATTERN_START, PATTERN_START),
        // `or`, `as` and `include` are identifiers for users. Metadata keywords are also valid
        // identifiers in some places, but they are an unlikely suggestion.
        ("identifier", IDENT, EXTENDED_IDENT),
        ("string", STRING_START, STRING_START),
    ] {
        if set.contains_all(tokens) {
            result.push(category);
            set = set.difference(described);
        }
    }

    for kind in set.iter() {
        let description = kind.description();

        if !result.contains(&description) {
            result.push(description);
        }
    }

    result.into_iter().map(String::from).collect()
}
