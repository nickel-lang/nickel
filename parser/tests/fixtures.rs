//! Tests of the parser on hand-written fixtures, in the style of Ruff's parser tests.
//!
//! Fixtures live in `parser/resources`:
//!
//! - `valid/`: inputs that must parse without errors.
//! - `invalid/`: inputs that must report at least one error.
//!
//! Small invalid inputs can also be written as comments in the parser's source code, next to the
//! code they exercise (see [common::inline]).
//!
//! Each fixture is parsed as a term, unless its first line is a comment selecting another entry
//! point, such as `# entry: fixed_type` (see [Entry::from_header]).
//!
//! Valid fixtures are only checked to parse without errors: the golden test of the corpus, which
//! includes them, checks the parsed values. Invalid fixtures are snapshot tested: the snapshot
//! lists the errors (spans abbreviated as `start..end`), each followed by an excerpt of the source
//! pointing at it. Review new or changed snapshots with `cargo insta review`.

#[path = "common/mod.rs"]
mod common;

use std::{fmt::Write as _, fs, ops::Range, path::Path};

use nickel_lang_parser::{ast::AstAlloc, error::ParseError, files::Files, position::RawSpan};

use common::{
    inline,
    parsers::{self, Entry, Outcome},
};

fn parse_fixture(path: &Path) -> (String, Entry, Outcome) {
    let source = fs::read_to_string(path).unwrap();
    let entry = Entry::from_header(&source);
    let file_id = Files::empty().add(path.as_os_str(), source.clone());
    let outcome = parsers::parse(&AstAlloc::new(), file_id, entry, &source);

    (source, entry, outcome)
}

#[test]
fn valid() {
    insta::glob!("../resources/valid", "**/*.ncl", |path| {
        let (_, _, outcome) = parse_fixture(path);

        assert!(
            outcome.errors.is_empty() && outcome.value.is_some(),
            "{}: expected no parse errors, got:\n{:#?}",
            path.display(),
            outcome.errors
        );
    });
}

#[test]
fn invalid() {
    insta::glob!("../resources/invalid", "*.ncl", |path| {
        let (source, entry, outcome) = parse_fixture(path);

        assert!(
            !outcome.errors.is_empty(),
            "{}: expected at least one parse error, got none",
            path.display()
        );

        insta::with_settings!({
            description => format!("{entry:?}"),
            // The source is in the fixture file: no need to repeat it in the snapshot.
            omit_expression => true,
            prepend_module_to_snapshot => false,
        }, {
            insta::assert_snapshot!("invalid", render_errors(&source, &outcome.errors));
        });
    });
}

#[test]
fn inline_err() {
    for test in inline::collect() {
        let file_id = Files::empty().add(test.name.as_str(), test.source.clone());
        let outcome = parsers::parse(&AstAlloc::new(), file_id, Entry::Term, &test.source);

        assert!(
            !outcome.errors.is_empty(),
            "{}: expected at least one parse error, got none",
            test.name
        );

        insta::with_settings!({
            snapshot_suffix => test.name,
            omit_expression => true,
            prepend_module_to_snapshot => false,
        }, {
            insta::assert_snapshot!("inline_err", render_errors(&test.source, &outcome.errors));
        });
    }
}

/// List the errors, each followed by an excerpt of the source.
fn render_errors(source: &str, errors: &[ParseError]) -> String {
    let mut out = String::new();

    for error in errors {
        if !out.is_empty() {
            out.push('\n');
        }
        let rendering = parsers::canonicalize(&format!("{error:?}"));
        writeln!(out, "{rendering}").unwrap();
        out.push_str(&excerpt(source, error_span(error).map(RawSpan::to_range)));
    }

    out
}

/// The span of the primary label of the error in diagnostics.
fn error_span(error: &ParseError) -> Option<RawSpan> {
    match error {
        ParseError::UnexpectedEOF(..) => None,
        ParseError::ExternalFormatError(_, _, span) => *span,
        ParseError::UnboundTypeVariables(vars) => vars.first()?.pos.into_opt(),
        ParseError::DuplicateIdentInRecordPattern { ident, .. }
        | ParseError::DuplicateIdentInLetBlock { ident, .. } => ident.pos.into_opt(),
        ParseError::UnexpectedToken(span, _)
        | ParseError::ExtraToken(span)
        | ParseError::UnmatchedCloseBrace(span)
        | ParseError::InvalidEscapeSequence(span)
        | ParseError::InvalidAsciiEscapeCode(span)
        | ParseError::InvalidUnicodeEscapeCode(span)
        | ParseError::InvalidContract(span)
        | ParseError::SigilExprMissingColon(span)
        | ParseError::StringDelimiterMismatch {
            closing_delimiter: span,
            ..
        }
        | ParseError::InvalidRecordType {
            record_span: span, ..
        }
        | ParseError::TypeVariableKindMismatch { span, .. }
        | ParseError::TypedFieldWithoutDefinition {
            field_span: span, ..
        }
        | ParseError::InterpolationInStaticPath {
            path_elem_span: span,
            ..
        }
        | ParseError::DisabledFeature { span, .. }
        | ParseError::InvalidImportFormat { span }
        | ParseError::UnknownSigilSelector { span, .. }
        | ParseError::UnknownSigilAttribute { span, .. }
        | ParseError::MultipleFieldDecls {
            include_span: span, ..
        } => Some(*span),
    }
}

/// Show the source line where `span` starts, with carets under the span (up to the end of the
/// line). Errors without a span (such as an unexpected end of file) point at the end of the
/// source.
fn excerpt(source: &str, span: Option<Range<usize>>) -> String {
    let Range { start, end } = span.unwrap_or(source.len()..source.len());

    let line_start = source[..start].rfind('\n').map_or(0, |idx| idx + 1);
    let line_end = source[start..]
        .find('\n')
        .map_or(source.len(), |idx| start + idx);
    let line_number = source[..start].matches('\n').count() + 1;

    let line = &source[line_start..line_end];
    let col = source[line_start..start].chars().count();
    let width = source[start..end.min(line_end)].chars().count().max(1);
    let gutter = " ".repeat(line_number.to_string().len());

    format!(
        "{gutter} |\n{line_number} | {line}\n{gutter} | {}{}{}\n",
        " ".repeat(col),
        "^".repeat(width),
        if end > line_end { "..." } else { "" }
    )
}

#[test]
fn excerpt_points_at_span() {
    let source = "let x = 1\nin x +\n";

    assert_eq!(excerpt(source, Some(13..14)), "  |\n2 | in x +\n  |    ^\n");
    assert_eq!(
        excerpt(source, Some(4..12)),
        "  |\n1 | let x = 1\n  |     ^^^^^...\n"
    );
    assert_eq!(excerpt(source, None), "  |\n3 | \n  | ^\n");
}
