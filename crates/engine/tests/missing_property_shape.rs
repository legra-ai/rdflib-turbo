//! A value of sh:property about which the shapes graph says nothing.
use pyshacl_turbo_engine::{CompiledShapes, Error, IndexedShapesSource, RdfSyntax};

fn compile(shapes: &str) -> Result<CompiledShapes, Error> {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> . {shapes}"
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    CompiledShapes::compile(shapes, false)
}

fn missing(shapes: &str) -> Vec<(String, String)> {
    compile(shapes)
        .unwrap()
        .missing_property_shapes()
        .iter()
        .map(|m| (m.shape.to_string(), m.property.to_string()))
        .collect()
}

#[test]
fn a_missing_property_shape_is_named_for_each_shape_that_needs_it() {
    let pair = |shape: &str| {
        (
            format!("<http://example.org/{shape}>"),
            "<http://example.org/M>".to_owned(),
        )
    };
    let shapes =
        "ex:S a sh:NodeShape ; sh:property ex:M . ex:T a sh:NodeShape ; sh:property ex:M .";
    assert_eq!(missing(shapes), [pair("S"), pair("T")]);
    let deactivated = "ex:S a sh:NodeShape ; sh:property ex:M ; sh:deactivated true .";
    assert!(missing(deactivated).is_empty());
    let described = "ex:S a sh:NodeShape ; sh:property ex:M . ex:M sh:path ex:p .";
    assert!(missing(described).is_empty());
}

/// Such a program cannot use the faster way that only reads the selected values.
#[test]
fn a_program_with_a_missing_property_shape_reads_the_indexed_graph() {
    let program = compile("ex:S sh:targetNode ex:a ; sh:property ex:M .").unwrap();
    assert!(!program.uses_selected_frames_only());
    let program = compile("ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ] .").unwrap();
    assert!(program.uses_selected_frames_only());
}

#[test]
fn a_described_shape_without_a_path_is_refused() {
    for shape in ["ex:M . ex:M ex:label 1", "[]", "1"] {
        let error = compile(&format!("ex:S a sh:NodeShape ; sh:property {shape} ."))
            .err()
            .expect("an error");
        assert!(error.to_string().contains("without sh:path"), "{error}");
    }
}
