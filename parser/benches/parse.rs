//! Parsing throughput benchmarks.
//!
//! Each input is benchmarked twice: lexing alone, and lexing + parsing into an [`Ast`]. The
//! difference between the two is the cost of the parser proper, which is what the recursive
//! descent rewrite is meant to improve (together with compile times).
//!
//! Run with `cargo bench -p nickel-lang-parser --bench parse`.

use std::{hint::black_box, path::PathBuf};

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use nickel_lang_parser::{
    ErrorTolerantParser, ast::AstAlloc, files::Files, grammar::TermParser, lexer::Lexer,
};

/// Inputs, relative to the repository root. They are read at runtime rather than with
/// `include_str!` so that the published crate doesn't depend on files outside of it.
const INPUTS: &[&str] = &[
    // Large, idiomatic, heavily annotated library code.
    "core/stdlib/std.ncl",
    // Contract-heavy code using a lot of primops.
    "core/stdlib/internals.ncl",
    // A port of a Nix library: lots of functions and pattern matching.
    "core/benches/nixpkgs/lists.ncl",
    // Large record types/contracts, typical of configuration schemas.
    "core/benches/mantis/schemas/nomad/types.ncl",
];

fn read_input(relative: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn bench_inputs(c: &mut Criterion) {
    for relative in INPUTS {
        let source = read_input(relative);
        let mut files = Files::empty();
        let file_id = files.add(*relative, source.clone());

        let mut group = c.benchmark_group(*relative);
        group.throughput(Throughput::Bytes(source.len() as u64));

        group.bench_function(BenchmarkId::from_parameter("lex"), |b| {
            b.iter(|| {
                let tokens = Lexer::new(black_box(&source)).count();
                black_box(tokens)
            })
        });

        group.bench_function(BenchmarkId::from_parameter("lex+parse"), |b| {
            b.iter(|| {
                let alloc = AstAlloc::new();
                let ast = TermParser::new()
                    .parse_strict(&alloc, file_id, Lexer::new(black_box(&source)))
                    .expect("benchmark inputs must parse");
                // Make sure the AST isn't optimized away, but don't measure dropping the arena
                // separately: it's part of the real cost of a parse.
                black_box(&ast);
            })
        });

        group.finish();
    }
}

criterion_group!(benches, bench_inputs);
criterion_main!(benches);
