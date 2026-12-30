//! Tests written as comments in the parser's source code, next to the code they exercise.
//!
//! ```text
//! // test_err recover_array_element
//! // [1, 2 +, 3]
//! ```
//!
//! The lines after `// test_err <name>` are a term that must report at least one error. It ends at
//! the first line that doesn't start with `// `.

use std::{fs, path::Path};

pub struct InlineTest {
    pub name: String,
    pub source: String,
}

/// Collect the tests of `parser/src/parser`.
pub fn collect() -> Vec<InlineTest> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/parser");
    let mut tests = Vec::new();

    for entry in fs::read_dir(dir).unwrap() {
        let rust_source = fs::read_to_string(entry.unwrap().path()).unwrap();
        let mut lines = rust_source.lines().map(str::trim_start);

        while let Some(line) = lines.next() {
            if let Some(name) = line.strip_prefix("// test_err ") {
                let source = lines
                    .by_ref()
                    .map_while(|line| line.strip_prefix("// "))
                    .flat_map(|line| [line, "\n"])
                    .collect();

                tests.push(InlineTest {
                    name: name.to_owned(),
                    source,
                });
            }
        }
    }

    // `read_dir` doesn't guarantee any order, but the mutants depend on it.
    tests.sort_by(|a, b| a.name.cmp(&b.name));
    assert!(!tests.is_empty(), "no inline tests in the parser");
    tests
}
