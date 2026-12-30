//! Check that deeply nested input doesn't overflow the stack, for each way to nest constructs.

use nickel_lang_parser::{
    ErrorTolerantParser, ast::AstAlloc, files::Files, grammar::TermParser, lexer::Lexer,
};

const DEPTH: usize = 2_000;

/// Much less than what the parser needs for [DEPTH] levels, even in release builds.
const STACK_SIZE: usize = 256 * 1024;

/// Parse a term on a small stack, and return the number of errors.
fn count_errors(source: String) -> usize {
    std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let file_id = Files::empty().add("<nesting>", source.as_str());
            let alloc = AstAlloc::new();
            let (_, errors) = TermParser::new()
                .parse_tolerant(&alloc, file_id, Lexer::new(&source))
                .expect("terms are always recovered from");
            errors.errors.len()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Generate a test that parses `prefix`, then `open` [DEPTH] times, `middle`, `close` [DEPTH] times
/// and `suffix`.
macro_rules! nesting {
    ($($name:ident: $prefix:literal, $open:literal, $middle:literal, $close:literal, $suffix:literal;)*) => {
        $(
            #[test]
            fn $name() {
                let (open, close) = ($open.repeat(DEPTH), $close.repeat(DEPTH));
                let source = [$prefix, &open, $middle, &close, $suffix].concat();
                assert_eq!(count_errors(source), 0);
            }
        )*
    };
}

nesting! {
    // Terms
    parentheses: "", "(", "1", ")", "";
    arrays: "", "[", "1", "]", "";
    records: "", "{ a = ", "1", "}", "";
    applications: "", "f (", "1", ")", "";
    primop_applications: "", "%typeof% (", "1", ")", "";
    operators_and_parentheses: "", "1 + (", "1", ")", "";
    negations: "", "- ", "1", "", "";
    boolean_negations: "", "! ", "true", "", "";
    functions: "", "fun x => ", "1", "", "";
    let_bodies: "", "let x = 1 in ", "1", "", "";
    let_values: "", "let x = ", "1", " in x", "";
    conditions: "", "if ", "true", " then true else false", "";
    else_branches: "", "if true then 1 else ", "1", "", "";
    match_branches: "", "match { _ => ", "1", "}", "";
    interpolated_strings: "", "\"%{", "x", "}\"", "";
    multiline_strings: "", "m%\"%{", "x", "}\"%", "";
    dynamic_fields: "", "{ \"%{", "x", "}\" = 1 }", "";

    // Types
    arrows: "x | ", "Number -> ", "Number", "", "";
    foralls: "x | ", "forall a. ", "Number", "", "";
    array_types: "x | ", "Array (", "Number", ")", "";
    dictionary_types: "x | ", "{ _ : ", "Number", "}", "";
    dictionary_contracts: "x | ", "{ _ | ", "Number", "}", "";
    record_types: "x | ", "{ a : ", "Number", "}", "";
    enum_types: "x | ", "[| 'A ", "Number", "|]", "";

    // Patterns
    array_patterns: "fun ", "[", "x", "]", " => 1";
    record_patterns: "fun ", "{ a = ", "x", "}", " => 1";
    enum_patterns: "fun ", "('A ", "x", ")", " => 1";
    default_values: "", "fun { a ? ", "1", "} => 1", "";
}

#[test]
fn unclosed_delimiters() {
    for open in ["(", "[", "{ a = ", "let x = ", "[| 'A ", "\"%{"] {
        assert_ne!(count_errors(open.repeat(DEPTH)), 0, "{open}");
    }
}
