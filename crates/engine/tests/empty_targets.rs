//! Target queries that can never find a focus node.
use pyshacl_turbo_engine::{
    CompiledShapes, DeclarationKind, Error, IndexedShapesSource, RdfSyntax,
};

fn shapes_with_empty_targets(select: &str, more: &str) -> Result<Vec<String>, Error> {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
         ex:S a sh:NodeShape ; sh:target [ a sh:SPARQLTarget ; sh:select '{select}' ] . {more}"
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    let shapes = CompiledShapes::compile(shapes, true)?;
    Ok(shapes
        .shapes_with_empty_targets()
        .iter()
        .map(ToString::to_string)
        .collect())
}

#[test]
fn a_query_that_never_sets_this_is_reported_with_its_shape() {
    for select in [
        "SELECT ?this {}",
        "SELECT ?this { ?x ?p ?o }",
        "SELECT ?this { ?x ?p ?o MINUS { ?this ?p 1 } }",
    ] {
        let found = shapes_with_empty_targets(select, "").unwrap();
        assert_eq!(found, ["<http://example.org/S>"], "{select}");
    }
}

#[test]
fn a_query_that_can_set_this_is_not_reported() {
    for select in [
        "SELECT ?this { ?this ?p ?o }",
        "SELECT ?this { ?x ?p ?o OPTIONAL { ?this ?p 1 } }",
        "SELECT (?x AS ?this) { ?x ?p ?o }",
    ] {
        let found = shapes_with_empty_targets(select, "").unwrap();
        assert!(found.is_empty(), "{select}");
    }
}

#[test]
fn a_deactivated_shape_is_not_reported() {
    let found = shapes_with_empty_targets("SELECT ?this {}", "ex:S sh:deactivated true .");
    assert!(found.unwrap().is_empty());
}

#[test]
fn a_query_that_does_not_return_this_is_refused() {
    assert!(matches!(
        shapes_with_empty_targets("SELECT ?x { ?x ?p ?o }", ""),
        Err(Error::Malformed {
            kind: DeclarationKind::Shape,
            ..
        })
    ));
}
