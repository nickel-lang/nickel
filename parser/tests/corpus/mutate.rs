//! Token-level mutation of corpus inputs.
//!
//! The corpus is mostly made of valid programs. To check that the parsers agree on invalid inputs
//! as well (and on unusual valid ones), we derive mutants from small inputs by deleting,
//! duplicating, swapping, inserting or replacing tokens. Mutation is deterministic, given a seed.

use std::collections::BTreeSet;

use nickel_lang_parser::lexer::Lexer;

use super::corpus::Case;

/// Tokens to insert or to replace existing tokens with.
const VOCABULARY: &[&str] = &[
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ",",
    ";",
    ":",
    "|",
    "=",
    "=>",
    "->",
    ".",
    "..",
    "@",
    "?",
    "or",
    "as",
    "include",
    "let",
    "rec",
    "in",
    "fun",
    "if",
    "then",
    "else",
    "match",
    "forall",
    "import",
    "'A",
    "'\"a b\"",
    "x",
    "1",
    "-",
    "!",
    "+",
    "*",
    "==",
    "!=",
    "&&",
    "||",
    "|>",
    "&",
    "++",
    "_",
    "\"s\"",
    "\"%{x}\"",
    "m%\"s\"%",
    "Number",
    "Dyn",
    "Array",
    "[|",
    "|]",
    "doc",
    "default",
    "priority",
    "optional",
    "not_exported",
    "force",
    "null",
    "true",
    "%typeof%",
    "%seal%",
    "%string/replace%",
    "%enum/embed%",
];

/// Inputs larger than this aren't mutated: mutants of small inputs are easier to read, and cheaper
/// to parse.
const MAX_SIZE: usize = 300;

/// A xorshift pseudo-random number generator: we only need determinism and cheapness.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// Derive up to `count` distinct mutants from the small cases of `cases`.
pub fn mutants(cases: &[Case], count: usize, seed: u64) -> Vec<Case> {
    let bases: Vec<(&Case, Vec<(usize, usize)>)> = cases
        .iter()
        .filter(|case| case.source.len() <= MAX_SIZE)
        .filter_map(|case| {
            let tokens: Vec<_> = Lexer::new(&case.source)
                .map_while(Result::ok)
                .map(|(start, _, end)| (start, end))
                .collect();
            (!tokens.is_empty()).then_some((case, tokens))
        })
        .collect();

    if bases.is_empty() {
        return Vec::new();
    }

    let mut rng = Rng(seed.max(1));
    let mut seen = BTreeSet::new();
    let mut result = Vec::with_capacity(count);

    // Mutants can collide with each other or with their base; bound the number of attempts.
    for _ in 0..count * 2 {
        if result.len() == count {
            break;
        }

        let (base, tokens) = &bases[rng.below(bases.len())];
        let src = &base.source;
        let idx = rng.below(tokens.len());
        let (start, end) = tokens[idx];
        let word = VOCABULARY[rng.below(VOCABULARY.len())];

        let (kind, source) = match rng.below(5) {
            0 => ("delete", format!("{}{}", &src[..start], &src[end..])),
            1 => ("duplicate", format!("{} {}", &src[..end], &src[start..])),
            2 if idx + 1 < tokens.len() => {
                let (next_start, next_end) = tokens[idx + 1];
                (
                    "swap",
                    format!(
                        "{}{}{}{}{}",
                        &src[..start],
                        &src[next_start..next_end],
                        &src[end..next_start],
                        &src[start..end],
                        &src[next_end..]
                    ),
                )
            }
            3 => (
                "insert",
                format!("{} {word} {}", &src[..start], &src[start..]),
            ),
            _ => ("replace", format!("{}{word}{}", &src[..start], &src[end..])),
        };

        if source != *src && seen.insert((base.entry, source.clone())) {
            result.push(Case {
                name: format!("{}~{kind}#{}", base.name, result.len()),
                entry: base.entry,
                source,
            });
        }
    }

    result
}
