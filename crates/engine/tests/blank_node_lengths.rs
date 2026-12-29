//! Blank nodes under the string constraints.
//!
//! SHACL 1.0, sections 4.4.1 to 4.4.3: "or where v is a blank node, there is a validation result".
use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::{CompiledShapes, IndexedShapesSource, Options, parse_dataset};

/// The values with a result, for a blank node, an empty string and an IRI.
fn rejected(shape: &str) -> Vec<String> {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
         ex:S {shape} ."
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    let mut data = parse_dataset(
        "@prefix ex: <http://example.org/> . ex:a ex:v [ a ex:Blank ], '', ex:iri .",
        RdfSyntax::Turtle,
        None,
    )
    .unwrap();
    let report = CompiledShapes::compile(shapes, false)
        .unwrap()
        .validate(&mut data, Options::default())
        .unwrap();
    let mut found: Vec<_> = report
        .graph
        .iter()
        .filter(|quad| quad.predicate.as_str().ends_with("#value"))
        .map(|quad| {
            if quad.object.is_blank_node() {
                "blank".to_owned()
            } else {
                quad.object.to_string()
            }
        })
        .collect();
    found.sort();
    assert_eq!(report.conforms, found.is_empty(), "{shape}");
    found
}

#[test]
fn a_blank_node_never_satisfies_a_length_or_pattern() {
    for constraint in ["sh:minLength 0", "sh:maxLength 1000", "sh:pattern \"\""] {
        for shape in [
            format!("a sh:PropertyShape ; sh:targetNode ex:a ; sh:path ex:v ; {constraint}"),
            format!("a sh:NodeShape ; sh:targetObjectsOf ex:v ; {constraint}"),
        ] {
            assert_eq!(rejected(&shape), ["blank"], "{shape}");
        }
    }
}
