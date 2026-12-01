use super::*;

fn program() -> CompiledShapes {
    let shapes = crate::IndexedShapesSource::parse_graph(
        "@prefix sh:<http://www.w3.org/ns/shacl#>. <urn:S> sh:targetNode <urn:x>; sh:class <urn:C>.",
        oxigraph::io::RdfFormat::Turtle, None,
    ).unwrap();
    CompiledShapes::compile(shapes, false).unwrap()
}

#[test]
fn conformance_probe_retains_no_rows_across_many_violations() {
    let program = program();
    let focus = iri("urn:", "x").into();
    let mut results = Results::probe(&program.shapes, (false, false));
    // bounded: a fixed ten-thousand-emission memory regression.
    for _ in 0..10_000 {
        results.push(Violation::new(
            0,
            &program.shapes[0],
            &focus,
            "ClassConstraintComponent",
            None,
        ));
    }
    assert!(!results.is_empty());
    assert!(results.retained_rows().is_empty());
    let mut child = results.nested();
    assert!(child.is_empty());
    child.push(Violation::new(
        0,
        &program.shapes[0],
        &focus,
        "ClassConstraintComponent",
        None,
    ));
    assert!(!child.is_empty());
    assert!(child.retained_rows().is_empty());
}
