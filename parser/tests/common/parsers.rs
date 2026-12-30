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

impl Entry {
    /// Read the entry point from an optional `# entry: <name>` header on the first line of a
    /// source. Defaults to [Entry::Term].
    pub fn from_header(source: &str) -> Entry {
        let Some(name) = source
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("# entry:"))
        else {
            return Entry::Term;
        };

        match name.trim() {
            "term" => Entry::Term,
            "extended_term" => Entry::ExtendedTerm,
            "fixed_type" => Entry::FixedType,
            "static_field_path" => Entry::StaticFieldPath,
            "cli_field_assignment" => Entry::CliFieldAssignment,
            other => panic!("unknown entry point `{other}` in header"),
        }
    }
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
