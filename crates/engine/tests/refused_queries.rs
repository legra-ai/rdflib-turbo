//! The errors for queries that SHACL 1.0 forbids say what to write instead.
use pyshacl_turbo_engine::{CompiledShapes, Error, IndexedShapesSource, RdfSyntax};

fn compile(query: &str) -> Result<(), Error> {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
         ex:S a sh:NodeShape ; sh:targetNode ex:a ; sh:sparql [ sh:select '{query}' ] ."
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    CompiledShapes::compile(shapes, false).map(|_| ())
}

fn failure(query: &str) -> String {
    match compile(query) {
        Err(Error::ValidationFailure(message)) => message,
        other => panic!("no validation failure: {other:?}"),
    }
}

#[test]
fn a_subquery_without_the_focus_node_names_the_rule_and_the_repair() {
    let message = failure(
        "SELECT $this WHERE { { SELECT (COUNT(?x) AS ?n) WHERE { $this ?p ?x } } FILTER (?n > 2) }",
    );
    for part in [
        "project $this",
        "SHACL 1.0, appendix A",
        "GROUP BY",
        "SHACL 1.2",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
    // The repair that the text gives.
    compile(
        "SELECT $this WHERE { { SELECT $this (COUNT(?x) AS ?n) WHERE { $this ?p ?x } \
         GROUP BY $this } FILTER (?n > 2) }",
    )
    .unwrap();
}

#[test]
fn values_names_the_rule_and_the_repair() {
    let message = failure("SELECT $this WHERE { VALUES ?x { 1 2 } $this ?p ?x }");
    for part in [
        "VALUES",
        "SHACL 1.0, appendix A",
        "FILTER (?x IN (...))",
        "SHACL 1.2",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
    compile("SELECT $this WHERE { $this ?p ?x FILTER (?x IN (1, 2)) }").unwrap();
}
