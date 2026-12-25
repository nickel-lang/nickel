use nickel_lang_core::{
    eval::cache::CacheImpl,
    program::{Program, ProgramBuilder},
    term::{TypeAnnotation, make as mk_term, record::FieldMetadata},
    typ::TypeF,
};

use nickel_lang_utils::test_program::TestProgram;

trait ProgramExt {
    fn with_field_path(self, path: &str) -> Self;
}

impl ProgramExt for Program<CacheImpl> {
    fn with_field_path(mut self, path: &str) -> Self {
        self.field = self.parse_field_path(path.to_owned()).unwrap();
        self
    }
}

fn program_from(src: &'static str) -> TestProgram {
    ProgramBuilder::new()
        .add_source_string(src, "regr_tests")
        .with_trace(std::io::stderr())
        .build()
        .unwrap()
}

#[test]
pub fn test_query_metadata_basic() {
    let result = program_from("{val | doc \"Test basic\" = (1 + 1)}")
        .with_field_path("val")
        .query()
        .unwrap();

    assert_eq!(result.metadata.doc(), Some("Test basic"));
    assert_eq!(result.value.unwrap().without_pos(), mk_term::integer(2));
}

#[test]
pub fn test_query_metadata_after_record_filter() {
    let result = program_from(
        "{ r = std.record.filter (fun name _ => name != \"zone\") { zone = 1, val | doc \"kept\" = 2 } }",
    )
    .with_field_path("r.val")
    .query()
    .unwrap();

    assert_eq!(result.metadata.doc(), Some("kept"));
}

#[test]
pub fn test_query_metadata_after_record_freeze() {
    let path = "value";
    let result = program_from(
        "std.record.freeze { value : Number | std.number.Integer | doc \"kept\" = 10 }",
    )
    .with_field_path(path)
    .query()
    .unwrap();
    let metadata = result.metadata.as_ref().unwrap();

    assert!(metadata.annotation.contracts.is_empty());
    assert!(metadata.annotation.typ.is_some());
    assert_eq!(metadata.doc.as_deref(), Some("kept"));
}

#[test]
pub fn test_query_with_wildcard() {
    let path = "value";

    /// Checks whether `lhs` and `rhs` both evaluate to terms with the same static type
    #[track_caller]
    fn assert_types_eq(lhs: &'static str, rhs: &'static str, path: &str) {
        let term1 = program_from(lhs).with_field_path(path).query().unwrap();
        let term2 = program_from(rhs).with_field_path(path).query().unwrap();
        let (
            Some(FieldMetadata {
                annotation:
                    TypeAnnotation {
                        typ: Some(contract1),
                        ..
                    },
                ..
            }),
            Some(FieldMetadata {
                annotation:
                    TypeAnnotation {
                        typ: Some(contract2),
                        ..
                    },
                ..
            }),
        ) = (term1.metadata.as_ref(), term2.metadata.as_ref())
        else {
            panic!();
        };

        // Since RFC005, we closurize the contracts attached to fields, which makes comparing
        // them after transformation quite hard. We can only rely on the original types as
        // stored inside the label, which is the one used for reporting anyway.
        // assert_eq!(contract1.types, contract2.types);
        assert_eq!(
            contract1.label.typ.as_ref().clone().without_pos(),
            contract2.label.typ.as_ref().clone().without_pos()
        );
    }

    // Without wildcard, the result has no type annotation
    let result = program_from("{value = 10}")
        .with_field_path(path)
        .query()
        .unwrap();

    assert!(result.metadata.is_empty());
    // assert!(matches!(
    //     result.metadata.as_ref(),
    //     Some(FieldMetadata {
    //         annotation: TypeAnnotation { typ: None, .. },
    //         ..
    //     }),
    // ));

    // With a wildcard, there is a type annotation, inferred to be Number
    assert_types_eq("{value : _ = 10}", "{value : Number = 10}", path);

    // Wildcard infers record type
    assert_types_eq(
        r#"{value : _ = {foo = "quux"}}"#,
        r#"{value : {foo: String} = {foo = "quux"}}"#,
        path,
    );

    // Wildcard infers function type, infers inside `let`
    assert_types_eq(
        r#"{value : _ = let f = fun x => x + 1 in f}"#,
        r#"{value : Number -> Number = (fun x => x + 1)}"#,
        path,
    );
}

/// Type annotations don't propagate through merging. When the annotated value is overridden or
/// merged with another value, the merged field must not report the type annotation, neither as a
/// type nor as a contract. See https://github.com/nickel-lang/nickel/issues/2732.
#[test]
pub fn test_query_merged_type_annotations() {
    let path = "value";

    #[track_caller]
    fn assert_no_annotation(src: &'static str, path: &str) {
        let result = program_from(src).with_field_path(path).query().unwrap();
        if let Some(metadata) = result.metadata.as_ref() {
            assert!(
                metadata.annotation.is_empty(),
                "unexpected annotation for {src}"
            );
        }
    }

    assert_no_annotation(
        r#"{ value : Number = 10 } & { value | force = "foo" }"#,
        path,
    );
    assert_no_annotation(
        r#"{ value : { foo : Number } = { foo = 1 } } & { value : { bar : Number } = { bar = 1 } }"#,
        path,
    );

    // The type annotation of the value that wins is kept.
    let result = program_from(r#"{ value : Number | default = 10 } & { value : String = "foo" }"#)
        .with_field_path(path)
        .query()
        .unwrap();
    let annotation = &result.metadata.as_ref().unwrap().annotation;
    assert!(matches!(
        annotation.typ.as_ref().map(|ty| &ty.typ.typ),
        Some(TypeF::String)
    ));
    assert!(annotation.contracts.is_empty());
}

/// Mapping over a record replaces the values of the fields, so the type annotations of the original
/// values don't hold anymore. Applying a contract doesn't replace the values, and must keep them.
/// See https://github.com/nickel-lang/nickel/issues/2734.
#[test]
pub fn test_query_record_map_type_annotations() {
    let path = "value";

    #[track_caller]
    fn has_type_annotation(src: &'static str, path: &str) -> bool {
        let result = program_from(src).with_field_path(path).query().unwrap();

        result
            .metadata
            .as_ref()
            .is_some_and(|metadata| metadata.annotation.typ.is_some())
    }

    for src in [
        r#"std.record.map (fun _ _ => "x") { value : Number = 1 }"#,
        r#"std.record.map_values (fun _ => "x") { value : Number = 1 }"#,
    ] {
        assert!(
            !has_type_annotation(src, path),
            "stale type annotation for {src}"
        );
    }

    for src in [
        "{ value : Number = 1 } | { value | Number }",
        "{ value : Number = 1 } | { _ : Number }",
    ] {
        assert!(
            has_type_annotation(src, path),
            "missing type annotation for {src}"
        );
    }
}
