//! Snapshot tests of the parser on hand-written fixtures, in the style of Ruff's parser tests.
//!
//! Fixtures live in `parser/resources`:
//!
//! - `valid/`: inputs that must parse without errors.
//! - `invalid/`: inputs that must report at least one error.
//! - `inline/ok/` and `inline/err/`: the same, but generated from comments in the parser's source
//!   code (see [inline_tests_are_up_to_date]). Don't edit them by hand.
//!
//! Each fixture is parsed as a term, unless its first line is a comment selecting another entry
//! point, such as `# entry: fixed_type` (see [Entry::from_header]). The snapshot shows the parsed
//! value (spans abbreviated as `start..end`) and the errors, each followed by an excerpt of the
//! source pointing at its first span. ASTs of valid fixtures are also checked against the span
//! invariants of [common::spans].
//!
//! Review new or changed snapshots with `cargo insta review`.

#[path = "common/mod.rs"]
mod common;

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use nickel_lang_parser::{ast::AstAlloc, files::Files};

use common::parsers::{self, Entry};

fn resources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("resources")
}

impl Entry {
    /// Read the entry point from an optional `# entry: <name>` header. Defaults to [Entry::Term].
    fn from_header(source: &str) -> Entry {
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
            other => panic!("unknown entry point `{other}` in fixture header"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expect {
    Valid,
    Invalid,
}

/// Check one fixture of `resources/<dir>`.
fn check_fixture(dir: &str, path: &Path, expect: Expect) {
    let source = fs::read_to_string(path).unwrap();
    let entry = Entry::from_header(&source);

    let alloc = AstAlloc::new();
    let file_id = Files::empty().add(path.as_os_str(), source.clone());
    let outcome = parsers::parse(&alloc, file_id, entry, &source);

    let mut snapshot = String::new();
    snapshot.push_str("## Value\n\n");
    match &outcome.value {
        Some(value) => snapshot.push_str(&parsers::prettify(value)),
        None => snapshot.push_str("<none>"),
    }
    snapshot.push('\n');

    if !outcome.errors.is_empty() {
        snapshot.push_str("\n## Errors\n");
        for error in &outcome.errors {
            let rendering = parsers::canonicalize(&format!("{error:?}"));
            write!(snapshot, "\n{}\n", parsers::prettify(&rendering)).unwrap();
            snapshot.push_str(&excerpt(&source, first_span(&rendering)));
        }
    }

    // The snapshot is named `<dir>@<path relative to dir>`. We set the suffix ourselves: `glob!`
    // uses the path relative to the common prefix of all the matched files, which is empty when
    // there's only one. `glob!` passes a canonical path, which on Windows starts with `\\?\`.
    let base = resources().join(dir).canonicalize().unwrap();
    let relative = path.strip_prefix(base).unwrap();
    let suffix = relative.to_string_lossy().replace('\\', "/");

    insta::with_settings!({
        snapshot_suffix => suffix,
        description => format!("{entry:?}"),
        // The source is in the fixture file: no need to repeat it in the snapshot.
        omit_expression => true,
        prepend_module_to_snapshot => false,
    }, {
        insta::assert_snapshot!(dir.replace('/', "_"), snapshot);
    });

    match expect {
        Expect::Valid => {
            assert!(
                outcome.errors.is_empty() && outcome.value.is_some(),
                "{}: expected no parse errors, got:\n{:#?}",
                path.display(),
                outcome.errors
            );

            if entry == Entry::Term {
                let alloc = AstAlloc::new();
                let (ast, _) = parsers::parse_term(&alloc, file_id, &source).unwrap();
                let violations = common::spans::check(alloc.alloc(ast), &source);
                assert!(
                    violations.is_empty(),
                    "{}: span invariants violated:\n{}",
                    path.display(),
                    violations
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
        }
        Expect::Invalid => assert!(
            !outcome.errors.is_empty(),
            "{}: expected at least one parse error, got none",
            path.display()
        ),
    }
}

/// Find the first abbreviated span (`<start>..<end>`) in a canonical rendering.
fn first_span(rendering: &str) -> Option<(usize, usize)> {
    let bytes = rendering.as_bytes();
    let mut idx = 0;

    while let Some(offset) = rendering[idx..].find("..") {
        let dots = idx + offset;
        let start_len = bytes[..dots]
            .iter()
            .rev()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end_len = bytes[dots + 2..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();

        if start_len > 0 && end_len > 0 {
            let start = rendering[dots - start_len..dots].parse().unwrap();
            let end = rendering[dots + 2..dots + 2 + end_len].parse().unwrap();
            return Some((start, end));
        }
        idx = dots + 2;
    }

    None
}

/// Show the source line where `span` starts, with carets under the span (up to the end of the
/// line). Errors without a span (such as an unexpected end of file) point at the end of the
/// source.
fn excerpt(source: &str, span: Option<(usize, usize)>) -> String {
    let (start, end) = span.unwrap_or((source.len(), source.len()));
    let (start, end) = (start.min(source.len()), end.min(source.len()));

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

/// Run `check_fixture` on every `.ncl` file of `resources/<dir>`, if there's any.
macro_rules! fixtures {
    ($dir:literal, $expect:expr) => {
        if has_fixtures(&resources().join($dir)) {
            insta::glob!(concat!("../resources/", $dir), "**/*.ncl", |path| {
                check_fixture($dir, path, $expect)
            });
        }
    };
}

fn has_fixtures(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.into_iter().any(|entry| {
            let path = entry.unwrap().path();
            path.is_dir() && has_fixtures(&path) || path.extension().is_some_and(|e| e == "ncl")
        })
    })
}

#[test]
fn valid() {
    fixtures!("valid", Expect::Valid);
}

#[test]
fn invalid() {
    fixtures!("invalid", Expect::Invalid);
}

#[test]
fn inline_ok() {
    fixtures!("inline/ok", Expect::Valid);
}

#[test]
fn inline_err() {
    fixtures!("inline/err", Expect::Invalid);
}

/// A test case written as a comment in the parser's source code, next to the code it exercises.
///
/// ```text
/// // test_ok record_field_path
/// // { a.b."c" = 1 }
/// ```
///
/// The block starts with `// test_ok <name>` or `// test_err <name>`, and continues until the
/// first line that isn't a `//` comment. The leading `// ` (or `//`) is stripped from each line.
#[derive(Debug, PartialEq, Eq)]
struct InlineTest {
    ok: bool,
    name: String,
    source: String,
}

fn extract_inline_tests(rust_source: &str) -> Vec<InlineTest> {
    let mut tests = Vec::new();
    let mut lines = rust_source.lines().map(str::trim_start).peekable();

    while let Some(line) = lines.next() {
        let header = line
            .strip_prefix("// test_ok ")
            .map(|name| (true, name))
            .or_else(|| line.strip_prefix("// test_err ").map(|name| (false, name)));

        let Some((ok, name)) = header else {
            continue;
        };

        let mut source = String::new();
        while let Some(line) = lines.next_if(|line| line.starts_with("//")) {
            let line = line.strip_prefix("//").unwrap();
            source.push_str(line.strip_prefix(' ').unwrap_or(line));
            source.push('\n');
        }

        tests.push(InlineTest {
            ok,
            name: name.trim().to_owned(),
            source,
        });
    }

    tests
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Regenerate `resources/inline/{ok,err}` from the inline tests in the parser's source code.
///
/// Fails if anything changed (files created, updated or deleted), so that CI catches stale
/// files. Run the tests again after a failure: the files are now up to date.
#[test]
fn inline_tests_are_up_to_date() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();

    // Expected content of `resources/inline`, relative path -> (content, origin).
    let mut expected: BTreeMap<PathBuf, (String, PathBuf)> = BTreeMap::new();

    for file in files {
        for test in extract_inline_tests(&fs::read_to_string(&file).unwrap()) {
            let relative = PathBuf::from(if test.ok { "ok" } else { "err" })
                .join(format!("{}.ncl", test.name));

            if let Some((_, origin)) =
                expected.insert(relative.clone(), (test.source, file.clone()))
            {
                panic!(
                    "duplicate inline test `{}` (in {} and {})",
                    test.name,
                    origin.display(),
                    file.display()
                );
            }
        }
    }

    let inline_dir = resources().join("inline");
    let mut changes = Vec::new();

    for kind in ["ok", "err"] {
        let dir = inline_dir.join(kind);
        fs::create_dir_all(&dir).unwrap();

        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(&inline_dir).unwrap().to_owned();

            if path.extension().is_some_and(|ext| ext == "ncl") && !expected.contains_key(&relative)
            {
                fs::remove_file(&path).unwrap();
                changes.push(format!("deleted {}", relative.display()));
            }
        }
    }

    for (relative, (content, _)) in &expected {
        let path = inline_dir.join(relative);
        if fs::read_to_string(&path).ok().as_ref() != Some(content) {
            fs::write(&path, content).unwrap();
            changes.push(format!("wrote {}", relative.display()));
        }
    }

    assert!(
        changes.is_empty(),
        "inline tests were out of date and have been regenerated: re-run the tests (and review \
        the new snapshots with `cargo insta review`).\n{}",
        changes.join("\n")
    );
}

#[test]
fn extracts_inline_tests() {
    let rust_source = indoc::indoc! {r#"
        fn parse_record(&mut self) {
            // test_ok record_field_path
            // { a.b."c" = 1 }
            let x = 1;

            // test_err record_unclosed
            //
            // {
            //   a = 1,
            //not_a_space = 2
        }
        // test_ok_but_not_a_header
        // test_ok
    "#};

    assert_eq!(
        extract_inline_tests(rust_source),
        vec![
            InlineTest {
                ok: true,
                name: "record_field_path".to_owned(),
                source: "{ a.b.\"c\" = 1 }\n".to_owned(),
            },
            InlineTest {
                ok: false,
                name: "record_unclosed".to_owned(),
                source: "\n{\n  a = 1,\nnot_a_space = 2\n".to_owned(),
            },
        ]
    );
}

#[test]
fn excerpt_points_at_span() {
    let source = "let x = 1\nin x +\n";

    assert_eq!(
        excerpt(source, Some((13, 14))),
        "  |\n2 | in x +\n  |    ^\n"
    );
    assert_eq!(
        excerpt(source, Some((4, 12))),
        "  |\n1 | let x = 1\n  |     ^^^^^...\n"
    );
    assert_eq!(excerpt(source, None), "  |\n3 | \n  | ^\n");
}
