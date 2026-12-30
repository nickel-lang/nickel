//! Collection of the test corpus: every piece of Nickel source we can find in the repository.
//!
//! Sources:
//!
//! - Every `.ncl` file of the repository (stdlib, examples, benchmarks, integration and snapshot
//!   tests, LSP fixtures, ...), parsed as a term unless its first line selects another entry
//!   point (see [Entry::from_header]). LSP fixtures bundling several files and LSP requests
//!   (`### /path` headers) are split into their constituent files.
//! - The tests written as comments in the parser's source code (see [inline]).
//! - The Nickel code blocks of the user manual (`doc/manual/*.md`), following the conventions of
//!   `core/tests/manual`: REPL inputs are parsed with the `ExtendedTerm` entry point.
//! - Inputs for the secondary entry points (`FixedType`, `StaticFieldPath`, `CliFieldAssignment`),
//!   mined from the ASTs of the corpus: see [mine].

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use crate::common::{inline, parsers::Entry};

use nickel_lang_parser::{
    ast::{Ast, Node, record::FieldPathElem, typ::Type},
    position::RawSpan,
    traverse::{TraverseAlloc, TraverseControl},
};

#[derive(Debug, Clone)]
pub struct Case {
    /// A human-readable name locating the case, such as `core/stdlib/std.ncl` or
    /// `doc/manual/syntax.md:120`.
    pub name: String,
    pub entry: Entry,
    pub source: String,
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the parser crate lives in a subdirectory of the repository")
        .to_owned()
}

/// Collect the primary corpus (files and manual snippets). Doesn't include mined cases.
pub fn collect() -> Vec<Case> {
    let root = repo_root();
    let mut cases = Vec::new();

    let mut ncl_files = Vec::new();
    walk(&root, &mut ncl_files);
    ncl_files.sort();

    for path in ncl_files {
        let name = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let Ok(source) = fs::read_to_string(&path) else {
            // Some test inputs are deliberately not valid UTF-8; they're testing the CLI, not the
            // parser.
            continue;
        };

        if source.starts_with("### /") {
            cases.extend(split_lsp_fixture(&name, &source));
        } else {
            cases.push(Case {
                name,
                entry: Entry::from_header(&source),
                source,
            });
        }
    }

    cases.extend(snippets(&root));
    cases.extend(inline::collect().into_iter().map(|test| Case {
        name: format!("inline/{}", test.name),
        entry: Entry::Term,
        source: test.source,
    }));

    let mut manual_pages: Vec<_> = fs::read_dir(root.join("doc/manual"))
        .expect("doc/manual exists")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    manual_pages.sort();

    for path in manual_pages {
        let name = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        cases.extend(manual_snippets(&name, &fs::read_to_string(&path).unwrap()));
    }

    cases
}

/// The one-line snippets of `parser/tests/corpus/snippets`. Each file holds the inputs of
/// one entry point (given by the file name), one per line. Empty lines and lines starting with
/// `#` are ignored.
fn snippets(root: &Path) -> Vec<Case> {
    let dir = root.join("parser/tests/corpus/snippets");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("the snippets directory exists")
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();

    let mut cases = Vec::new();

    for path in files {
        let entry = match path.file_stem().unwrap().to_str().unwrap() {
            "term" => Entry::Term,
            "extended_term" => Entry::ExtendedTerm,
            "fixed_type" => Entry::FixedType,
            "static_field_path" => Entry::StaticFieldPath,
            "cli_field_assignment" => Entry::CliFieldAssignment,
            other => panic!("unknown entry point for snippet file {other}"),
        };
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();

        for (idx, line) in fs::read_to_string(&path).unwrap().lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }

            cases.push(Case {
                name: format!("{name}:{}", idx + 1),
                entry,
                source: line.to_owned(),
            });
        }
    }

    cases
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();

        if entry.file_type().unwrap().is_dir() {
            // Skip build outputs, VCS data and hidden directories (editor state, worktrees, ...).
            if file_name.starts_with('.') || file_name == "target" || file_name == "node_modules" {
                continue;
            }
            walk(&path, out);
        } else if file_name.ends_with(".ncl") {
            out.push(path);
        }
    }
}

/// Split an LSP test fixture into its Nickel files. See `lsp/lsp-harness`: a fixture is a sequence
/// of files introduced by a `### /path` header, followed by `###`-prefixed TOML describing
/// requests.
fn split_lsp_fixture(name: &str, source: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut current: Option<(String, String)> = None;

    for line in source.lines() {
        if let Some(header) = line.strip_prefix("###") {
            cases.extend(current.take().map(|(path, source)| Case {
                name: format!("{name}#{path}"),
                entry: Entry::Term,
                source,
            }));

            let header = header.trim();
            if header.starts_with('/') {
                current = Some((header.to_owned(), String::new()));
            }
        } else if let Some((_, source)) = &mut current {
            source.push_str(line);
            source.push('\n');
        }
    }

    cases.extend(current.map(|(path, source)| Case {
        name: format!("{name}#{path}"),
        entry: Entry::Term,
        source,
    }));
    cases
}

/// Extract the Nickel code blocks of a markdown page, following the conventions of
/// `core/tests/manual`.
fn manual_snippets(name: &str, markdown: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    // (info string, line number of the opening fence, content)
    let mut block: Option<(String, usize, String)> = None;

    for (idx, line) in markdown.lines().enumerate() {
        let trimmed = line.trim_start();

        match &mut block {
            None => {
                if let Some(info) = trimmed.strip_prefix("```") {
                    block = Some((info.trim().to_owned(), idx + 1, String::new()));
                }
            }
            Some((info, start, content)) => {
                if trimmed.starts_with("```") {
                    cases.extend(snippet_cases(&format!("{name}:{start}"), info, content));
                    block = None;
                } else {
                    content.push_str(line);
                    content.push('\n');
                }
            }
        }
    }

    cases
}

fn snippet_cases(name: &str, info: &str, content: &str) -> Vec<Case> {
    let case = |suffix: String, entry, source: &str| Case {
        name: format!("{name}{suffix}"),
        entry,
        source: source.to_owned(),
    };

    match info {
        "nickel" | "nickel #parse" => vec![case(String::new(), Entry::Term, content)],
        "nickel #lines" => content
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(idx, line)| case(format!("+{idx}"), Entry::Term, line))
            .collect(),
        "nickel #repl" => repl_inputs(content)
            .into_iter()
            .enumerate()
            .map(|(idx, input)| case(format!("#{idx}"), Entry::ExtendedTerm, &input))
            .collect(),
        _ => Vec::new(),
    }
}

/// Extract the inputs of a REPL session block: an input starts with `> ` and continues on the
/// following lines that start with a space.
fn repl_inputs(content: &str) -> Vec<String> {
    let mut inputs = Vec::new();
    let mut current: Option<String> = None;

    for line in content.lines() {
        match (&mut current, line.strip_prefix("> ")) {
            (_, Some(first)) => {
                inputs.extend(current.take());
                current = Some(format!("{first}\n"));
            }
            (Some(input), None) if line.starts_with(' ') => {
                input.push_str(line);
                input.push('\n');
            }
            (Some(_), None) => inputs.extend(current.take()),
            (None, None) => (),
        }
    }

    inputs.extend(current);
    inputs
}

/// Mine inputs for the secondary entry points from the (successfully parsed) AST of a
/// [Entry::Term] case:
///
/// - The source of every type and contract annotation becomes a [Entry::FixedType] case.
/// - The source of every static field path becomes a [Entry::StaticFieldPath] case.
/// - `<static field path>=<value>`, for every field definition with a static path and a value,
///   becomes a [Entry::CliFieldAssignment] case.
///
/// Inputs are deduplicated, and returned as `(entry, source)` pairs.
pub fn mine<'ast>(ast: &'ast Ast<'ast>, source: &str) -> BTreeSet<(Entry, String)> {
    let mut mined = BTreeSet::new();
    let slice = |span: RawSpan| source.get(span.to_range()).map(str::to_owned);

    let add_type = |typ: &Type<'_>, mined: &mut BTreeSet<_>| {
        if let Some(text) = typ.pos.into_opt().and_then(slice) {
            mined.insert((Entry::FixedType, text));
        }
    };

    ast.traverse_ref(
        &mut |ast: &Ast<'_>, _: &()| {
            match &ast.node {
                Node::Annotated { annot, .. } => {
                    annot
                        .typ
                        .iter()
                        .chain(annot.contracts)
                        .for_each(|typ| add_type(typ, &mut mined));
                }
                Node::Let { bindings, .. } => {
                    for binding in bindings.iter() {
                        let annot = &binding.metadata.annotation;
                        annot
                            .typ
                            .iter()
                            .chain(annot.contracts)
                            .for_each(|typ| add_type(typ, &mut mined));
                    }
                }
                Node::Record(record) => {
                    for field_def in record.field_defs {
                        let annot = &field_def.metadata.annotation;
                        annot
                            .typ
                            .iter()
                            .chain(annot.contracts)
                            .for_each(|typ| add_type(typ, &mut mined));

                        let static_path = field_def
                            .path
                            .iter()
                            .all(|elem| matches!(elem, FieldPathElem::Ident(_)));
                        let first = field_def.path.first().and_then(path_elem_span);
                        let last = field_def.path.last().and_then(path_elem_span);

                        if let (true, Some(first), Some(last)) = (static_path, first, last) {
                            let path_text = source.get(first.start.to_usize()..last.end.to_usize());
                            let value_text = field_def
                                .value
                                .as_ref()
                                .and_then(|value| value.pos.into_opt())
                                .and_then(slice);

                            if let Some(path_text) = path_text {
                                mined.insert((Entry::StaticFieldPath, path_text.to_owned()));

                                if let Some(value_text) = value_text {
                                    mined.insert((
                                        Entry::CliFieldAssignment,
                                        format!("{path_text}={value_text}"),
                                    ));
                                }
                            }
                        }
                    }
                }
                _ => (),
            }

            TraverseControl::<(), ()>::Continue
        },
        &(),
    );

    mined
}

fn path_elem_span(elem: &FieldPathElem<'_>) -> Option<RawSpan> {
    match elem {
        FieldPathElem::Ident(id) => id.pos.into_opt(),
        FieldPathElem::Expr(expr) => expr.pos.into_opt(),
    }
}
