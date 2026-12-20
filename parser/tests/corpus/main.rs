//! Tests of the parser over a corpus of real Nickel code (see [corpus]).
//!
//! # Golden outcomes
//!
//! The `golden` test compares the parser's outcome on every input of the corpus with the outcome
//! recorded in `golden.txt`: either the parsed value, positions included, or the fact that the
//! input was rejected.
//!
//! An outcome is recorded as a digest of its rendering, and is keyed by a digest of the input
//! (and of its entry point). Inputs that are not in the golden file, such as inputs that were
//! added or modified since it was last updated, are skipped: modifying Nickel files of the
//! repository doesn't break this test, but changing how the parser handles them does.
//!
//! When the parser's output changes on purpose, update the golden file with
//! `NICKEL_CORPUS_BLESS=1`.
//!
//! Set `NICKEL_CORPUS_FILTER=<substring>` to only run the cases whose name contains the given
//! substring.

#[path = "../common/mod.rs"]
mod common;
mod corpus;

use common::parsers;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use nickel_lang_parser::{
    ast::AstAlloc,
    files::{FileId, Files},
};

use common::parsers::{Entry, Outcome};
use corpus::Case;

/// Maximum number of failures printed in full.
const MAX_REPORTED: usize = 10;

fn filter() -> Option<String> {
    std::env::var("NICKEL_CORPUS_FILTER").ok()
}

/// The primary corpus, filtered by `NICKEL_CORPUS_FILTER`.
fn primary_corpus() -> Vec<Case> {
    let cases = corpus::collect();
    assert!(
        cases.len() > 500,
        "the corpus is suspiciously small ({} cases): is the repository layout as expected?",
        cases.len()
    );

    match filter() {
        Some(filter) => cases
            .into_iter()
            .filter(|case| case.name.contains(&filter))
            .collect(),
        None => cases,
    }
}

/// The primary corpus, plus cases for the secondary entry points mined from its ASTs.
fn full_corpus() -> Vec<Case> {
    let primary = primary_corpus();
    let mut mined = BTreeMap::new();

    for case in primary.iter().filter(|case| case.entry == Entry::Term) {
        let alloc = AstAlloc::new();
        let file_id = Files::empty().add(case.name.as_str(), case.source.clone());

        if let Some((ast, errors)) = parsers::parse_term(&alloc, file_id, &case.source)
            && errors.is_empty()
        {
            for input in corpus::mine(&ast, &case.source) {
                // Keep the first case an input was mined from, to locate it.
                mined.entry(input).or_insert_with(|| case.name.clone());
            }
        }
    }

    let mut counters: BTreeMap<Entry, usize> = BTreeMap::new();
    let mined = mined.into_iter().map(|((entry, source), origin)| {
        let counter = counters.entry(entry).or_default();
        *counter += 1;

        Case {
            name: format!("{origin}~{entry:?}#{counter}"),
            entry,
            source,
        }
    });

    primary.into_iter().chain(mined).collect()
}

/// Parse a case, turning a panic into an error carrying the panic message.
fn parse_catching(alloc: &AstAlloc, file_id: FileId, case: &Case) -> Result<Outcome, String> {
    catch_panic(|| parsers::parse(alloc, file_id, case.entry, &case.source))
}

fn catch_panic<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_else(|| String::from("<no message>"))
    })
}

/// A 64-bit FNV-1a hash. Contrary to the hashers of the standard library, it's stable across
/// platforms and Rust versions, which golden digests require.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

/// The key of a case in the golden file: a digest of its entry point and source.
fn golden_key(case: &Case) -> String {
    format!(
        "{:016x}",
        fnv1a(format!("{:?}\0{}", case.entry, case.source).as_bytes())
    )
}

/// The outcome recorded in the golden file: a digest of the parsed value, or `rejected` if errors
/// were reported.
fn golden_outcome(outcome: &Outcome) -> String {
    match (&outcome.value, outcome.errors.is_empty()) {
        (Some(value), true) => format!("{:016x}", fnv1a(value.as_bytes())),
        _ => String::from("rejected"),
    }
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/golden.txt")
}

fn read_golden() -> BTreeMap<String, String> {
    let content = fs::read_to_string(golden_path()).unwrap_or_default();

    content
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (key, outcome) = line
                .split_once(' ')
                .unwrap_or_else(|| panic!("invalid line in the golden file: {line}"));
            (key.to_owned(), outcome.to_owned())
        })
        .collect()
}

fn write_golden(outcomes: &BTreeMap<String, String>) {
    let mut content = String::from(
        "# Golden parser outcomes for the corpus. See `main.rs`. Update with NICKEL_CORPUS_BLESS=1.\n",
    );

    for (key, outcome) in outcomes {
        content.push_str(&format!("{key} {outcome}\n"));
    }

    fs::write(golden_path(), content).unwrap();
}

#[test]
fn golden() {
    let bless = std::env::var("NICKEL_CORPUS_BLESS").is_ok_and(|value| value == "1");
    assert!(
        !(bless && filter().is_some()),
        "can't update the golden file with a filter: it would drop the filtered out cases"
    );

    let golden = read_golden();
    let mut outcomes = BTreeMap::new();
    let mut failures = Vec::new();
    let (mut checked, mut skipped) = (0, 0);
    let cases = full_corpus();

    for case in &cases {
        let file_id = Files::empty().add(case.name.as_str(), case.source.clone());
        let alloc = AstAlloc::new();
        let outcome = match parse_catching(&alloc, file_id, case) {
            Ok(outcome) => golden_outcome(&outcome),
            Err(message) => {
                failures.push((case, format!("the parser panicked: {message}")));
                continue;
            }
        };
        let key = golden_key(case);

        match golden.get(&key) {
            Some(expected) if *expected != outcome && !bless => {
                let explanation = match (expected.as_str(), outcome.as_str()) {
                    ("rejected", _) => "the input used to be rejected, but is now accepted",
                    (_, "rejected") => "the input used to be accepted, but is now rejected",
                    _ => "the parsed value differs",
                };
                failures.push((case, explanation.to_owned()));
            }
            Some(_) => checked += 1,
            None => skipped += 1,
        }

        outcomes.insert(key, outcome);
    }

    println!(
        "{} cases: {checked} checked against the golden file, {skipped} not in it",
        cases.len()
    );

    if bless {
        write_golden(&outcomes);
        return;
    }

    report_failures("differ from the golden file", cases.len(), &failures);
}

/// Panic with a report of `failures`, if any.
fn report_failures(what: &str, total: usize, failures: &[(&Case, String)]) {
    if failures.is_empty() {
        return;
    }

    let mut report = format!("{} of {total} cases {what}\n", failures.len());

    for (case, failure) in failures.iter().take(MAX_REPORTED) {
        report.push_str(&format!("\n=== {} ({:?})\n", case.name, case.entry));
        if case.entry != Entry::Term || case.source.len() < 200 {
            report.push_str(&format!("--- source:\n{}\n", case.source));
        }
        report.push_str(&format!("--- {failure}\n"));
    }

    if failures.len() > MAX_REPORTED {
        report.push_str(&format!(
            "\n... and {} more. Remaining failing cases:\n",
            failures.len() - MAX_REPORTED
        ));
        for (case, _) in failures.iter().skip(MAX_REPORTED) {
            report.push_str(&format!("  {} ({:?})\n", case.name, case.entry));
        }
    }

    panic!("{report}");
}

/// The golden file is keyed by digests: check that distinct inputs of the corpus get distinct
/// keys.
#[test]
fn golden_keys_are_distinct() {
    let cases = full_corpus();
    let inputs: BTreeSet<_> = cases
        .iter()
        .map(|case| (case.entry, case.source.as_str()))
        .collect();
    let keys: BTreeSet<_> = cases.iter().map(golden_key).collect();

    assert_eq!(inputs.len(), keys.len());
}
