//! Parsing of test inputs, with a uniform interface over the entry points and a canonical
//! rendering of their results.

use std::fmt::Debug;

use nickel_lang_parser::{
    ErrorTolerantParser, ExtendedTerm,
    ast::{Ast, AstAlloc},
    error::ParseError,
    files::FileId,
    grammar::{
        CliFieldAssignmentParser, ExtendedTermParser, FixedTypeParser, StaticFieldPathParser,
        TermParser,
    },
    lexer::Lexer,
};

/// The parser entry points (see `nickel_lang_parser::grammar`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entry {
    Term,
    ExtendedTerm,
    FixedType,
    StaticFieldPath,
    CliFieldAssignment,
}

/// The result of parsing one input with one entry point.
pub struct Outcome {
    /// A compact, canonical rendering of the parsed value, if the parser produced one. Positions
    /// are included. See [canonicalize].
    /// `None` if parsing failed without producing any value.
    pub value: Option<String>,
    /// All the errors reported, whether recoverable or not.
    pub errors: Vec<ParseError>,
}

impl Outcome {
    fn from_result<T: Debug>(result: Result<(T, Vec<ParseError>), ParseError>) -> Self {
        match result {
            Ok((value, errors)) => Outcome {
                value: Some(canonicalize(&format!("{value:?}"))),
                errors,
            },
            Err(error) => Outcome {
                value: None,
                errors: vec![error],
            },
        }
    }
}

/// Make a `{:?}` rendering deterministic.
///
/// The `excluded` field of `VarKind::{EnumRows, RecordRows}` is a `HashSet`, whose iteration
/// order (and thus `Debug` output) varies from one run to the next. We sort the elements of such
/// sets. They are identifiers, rendered as `` `label` `` or `` `label` (generated) ``.
///
/// We can't compare values with `PartialEq` instead of their `Debug` representation: `LocIdent`'s
/// equality ignores positions, which we want to compare.
///
/// We also abbreviate spans to `start..end`, dropping the file id, which doesn't depend on the
/// input.
pub fn canonicalize(rendering: &str) -> String {
    const MARKER: &str = "excluded: {";
    const GENERATED: &str = " (generated)";

    let rendering = abbreviate_spans(rendering);
    let mut out = String::with_capacity(rendering.len());
    let mut rest: &str = &rendering;

    while let Some(idx) = rest.find(MARKER) {
        out.push_str(&rest[..idx + MARKER.len()]);
        rest = &rest[idx + MARKER.len()..];

        let mut elems = Vec::new();
        // Each element is a backticked label, possibly followed by ` (generated)`. If we see
        // anything else, give up on this set and leave the rest untouched.
        while let Some(after_tick) = rest.strip_prefix('`') {
            let Some(close) = after_tick.find('`') else {
                break;
            };
            let mut len = close + 2;
            if rest[len..].starts_with(GENERATED) {
                len += GENERATED.len();
            }

            elems.push(&rest[..len]);
            rest = &rest[len..];

            match rest.strip_prefix(", ") {
                Some(next) => rest = next,
                None => break,
            }
        }

        elems.sort_unstable();
        out.push_str(&elems.join(", "));
    }

    out.push_str(rest);
    out
}

/// Replace each `RawSpan { src_id: FileId(<id>), start: ByteIndex(<start>), end: ByteIndex(<end>) }`
/// with `<start>..<end>`. (A hand-written scan: `regex` is slow in unoptimized test builds.)
fn abbreviate_spans(rendering: &str) -> String {
    const PREFIX: &str = "RawSpan { src_id: FileId(";

    // Parse `<digits><suffix>` at the start of `s`, returning the digits and the rest.
    fn number_then<'a>(s: &'a str, suffix: &str) -> Option<(&'a str, &'a str)> {
        let len = s.bytes().take_while(u8::is_ascii_digit).count();
        let rest = s[len..].strip_prefix(suffix)?;
        (len > 0).then(|| (&s[..len], rest))
    }

    let mut out = String::with_capacity(rendering.len());
    let mut rest = rendering;

    while let Some(idx) = rest.find(PREFIX) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + PREFIX.len()..];

        let parsed = number_then(after, "), start: ByteIndex(").and_then(|(_, after)| {
            let (start, after) = number_then(after, "), end: ByteIndex(")?;
            let (end, after) = number_then(after, ") }")?;
            Some((start, end, after))
        });

        match parsed {
            Some((start, end, after)) => {
                out.push_str(start);
                out.push_str("..");
                out.push_str(end);
                rest = after;
            }
            None => {
                out.push_str(PREFIX);
                rest = after;
            }
        }
    }

    out.push_str(rest);
    out
}

/// Re-indent a compact `{:?}` rendering, one field or element per line, for readable diffs. This
/// is a best-effort approximation of `{:#?}`, which we can't use directly: its size is quadratic in
/// the depth of the tree, which is prohibitive for some inputs of the corpus.
pub fn prettify(compact: &str) -> String {
    const GENERATED: &str = " (generated)";

    let bytes = compact.as_bytes();
    let mut out = String::with_capacity(compact.len() * 2);
    let mut depth = 0usize;
    let mut idx = 0;

    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', 4 * depth));
    };

    while idx < bytes.len() {
        match bytes[idx] {
            // Strings and identifiers are copied verbatim (we only split on ASCII delimiters, so
            // working on bytes is fine)
            delim @ (b'"' | b'`') => {
                let mut end = idx + 1;
                while end < bytes.len() && bytes[end] != delim {
                    end += if delim == b'"' && bytes[end] == b'\\' {
                        2
                    } else {
                        1
                    };
                }
                end = (end + 1).min(bytes.len());
                if delim == b'`' && compact[end..].starts_with(GENERATED) {
                    end += GENERATED.len();
                }
                out.push_str(&compact[idx..end]);
                idx = end;
                continue;
            }
            open @ (b'{' | b'(' | b'[') => {
                out.push(open as char);
                let next = bytes[idx + 1..].iter().position(|b| *b != b' ');
                let closing = next.map(|offset| bytes[idx + 1 + offset]);

                if matches!(closing, Some(b'}' | b')' | b']')) {
                    // Empty: `{}`, `()`, `[]` or `{ }`.
                    out.push(closing.unwrap() as char);
                    idx += 2 + next.unwrap();
                    continue;
                }

                depth += 1;
                newline(&mut out, depth);
                if bytes.get(idx + 1) == Some(&b' ') {
                    idx += 1;
                }
            }
            close @ (b'}' | b')' | b']') => {
                depth = depth.saturating_sub(1);
                let trimmed = out.trim_end_matches(' ').len();
                out.truncate(trimmed);
                newline(&mut out, depth);
                out.push(close as char);
            }
            b',' if bytes.get(idx + 1) == Some(&b' ') => {
                out.push(',');
                newline(&mut out, depth);
                idx += 1;
            }
            _ => {
                // Copy the whole UTF-8 character.
                let len = compact[idx..].chars().next().unwrap().len_utf8();
                out.push_str(&compact[idx..idx + len]);
                idx += len;
                continue;
            }
        }

        idx += 1;
    }

    out
}

/// `ExtendedTerm` doesn't implement `Debug`. This mirror does.
#[derive(Debug)]
#[allow(
    dead_code,
    reason = "the fields are only read through the Debug implementation"
)]
enum ExtendedTermRepr<'ast> {
    Term(Ast<'ast>),
    ToplevelLet(nickel_lang_parser::identifier::LocIdent, Ast<'ast>),
}

impl<'ast> From<ExtendedTerm<Ast<'ast>>> for ExtendedTermRepr<'ast> {
    fn from(ext: ExtendedTerm<Ast<'ast>>) -> Self {
        match ext {
            ExtendedTerm::Term(t) => ExtendedTermRepr::Term(t),
            ExtendedTerm::ToplevelLet(id, t) => ExtendedTermRepr::ToplevelLet(id, t),
        }
    }
}

/// Parse `source` with the given entry point, and render the result (see [Outcome]).
pub fn parse(alloc: &AstAlloc, file_id: FileId, entry: Entry, source: &str) -> Outcome {
    let lexer = Lexer::new(source);

    match entry {
        Entry::Term => Outcome::from_result(
            TermParser::new()
                .parse_tolerant(alloc, file_id, lexer)
                .map(|(t, e)| (t, e.errors)),
        ),
        Entry::ExtendedTerm => Outcome::from_result(
            ExtendedTermParser::new()
                .parse_tolerant(alloc, file_id, lexer)
                .map(|(t, e)| (ExtendedTermRepr::from(t), e.errors)),
        ),
        Entry::FixedType => Outcome::from_result(
            FixedTypeParser::new()
                .parse_tolerant(alloc, file_id, lexer)
                .map(|(t, e)| (t, e.errors)),
        ),
        Entry::StaticFieldPath => Outcome::from_result(
            StaticFieldPathParser::new()
                .parse_tolerant(alloc, file_id, lexer)
                .map(|(t, e)| (t, e.errors)),
        ),
        Entry::CliFieldAssignment => Outcome::from_result(
            CliFieldAssignmentParser::new()
                .parse_tolerant(alloc, file_id, lexer)
                .map(|(t, e)| (t, e.errors)),
        ),
    }
}

/// Parse a term and return the AST itself (and not only its rendering), for span validation and
/// mining. Returns `None` if the parse failed.
pub fn parse_term<'ast>(
    alloc: &'ast AstAlloc,
    file_id: FileId,
    source: &str,
) -> Option<(Ast<'ast>, Vec<ParseError>)> {
    TermParser::new()
        .parse_tolerant(alloc, file_id, Lexer::new(source))
        .ok()
        .map(|(t, e)| (t, e.errors))
}
