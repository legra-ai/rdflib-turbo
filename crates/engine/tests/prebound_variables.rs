//! What SHACL asks of the variables that a constraint query gets from outside.
use pyshacl_turbo_engine::{CompiledShapes, Error, IndexedShapesSource, RdfSyntax};

fn compile(shape: &str) -> Result<(), Error> {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
         ex:S a sh:NodeShape ; sh:targetNode ex:a ; {shape}"
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    CompiledShapes::compile(shapes, false).map(|_| ())
}
fn constraint(query: &str) -> Result<(), Error> {
    compile(&format!("sh:sparql [ sh:select '{query}' ] ."))
}
/// A query of a component with the parameter `min`.
fn validator(query: &str) -> Result<(), Error> {
    let (kind, property) = if query.starts_with("ASK") {
        ("sh:validator [ a sh:SPARQLAskValidator", "ask")
    } else {
        ("sh:nodeValidator [ a sh:SPARQLSelectValidator", "select")
    };
    compile(&format!(
        "ex:min 1 . ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:min ] ;
         {kind} ; sh:{property} '{query}' ] ."
    ))
}
fn failure(result: Result<(), Error>) -> String {
    match result {
        Err(Error::ValidationFailure(message)) => message,
        other => panic!("no validation failure: {other:?}"),
    }
}

/// SHACL 1.2 SPARQL joins the values to each basic graph pattern, also in a subquery.
#[test]
fn a_subquery_need_not_return_a_prebound_variable() {
    for query in [
        "SELECT $this WHERE { { SELECT ?o WHERE { $this ?p ?o } } FILTER (?o > $min) }",
        "SELECT $this WHERE { { SELECT ?s WHERE { ?s ?p $min } } }",
        "SELECT $this WHERE { { SELECT * WHERE { FILTER ($this = <urn:a>) } } }",
        "SELECT $this WHERE { ?s ?q <<( ?a ?b $min )>> { SELECT ?p WHERE { $this ?p ?o } } }",
        "ASK { { SELECT ?p WHERE { $this ?p $value, $min } } }",
        "ASK { FILTER EXISTS { SELECT ?p WHERE { $this ?p $value } } }",
    ] {
        validator(query).unwrap();
    }
}

#[test]
fn values_only_names_other_variables() {
    for query in [
        "SELECT $this WHERE { VALUES ?o { 1 2 } $this ?p ?o }",
        "SELECT $this ?value WHERE { $this ?p ?value } VALUES ?value { 1 }",
        "ASK { VALUES (?p ?o) { (<urn:p> UNDEF) } $value ?p ?o }",
    ] {
        validator(query).unwrap();
    }
    for query in [
        "SELECT $this WHERE { VALUES $this { <urn:a> } }",
        "SELECT $this WHERE { VALUES (?o $min) { (1 2) } $this ?p ?o }",
        "SELECT $this WHERE { { SELECT ?o WHERE { VALUES $shapesGraph { <urn:g> } $this ?p ?o } } }",
        "ASK { VALUES $value { <urn:a> } }",
    ] {
        let message = failure(validator(query));
        assert!(
            message.contains("VALUES for prebound"),
            "{query}: {message}"
        );
    }
}

#[test]
fn the_outermost_query_returns_only_the_focus_node() {
    validator("SELECT DISTINCT $this WHERE { $this ?p $min } LIMIT 1").unwrap();
    validator("ASK { $this ?p $value }").unwrap();
    failure(validator("SELECT $min WHERE { $this ?p $min }"));
}

#[test]
fn a_query_does_not_assign_a_prebound_variable() {
    for query in [
        "SELECT (?x AS ?this) WHERE { ?x ?p ?o }",
        "SELECT $this WHERE { BIND (1 AS ?this) }",
        "SELECT $this (1 AS ?shapesGraph) WHERE { $this ?p ?o }",
        "SELECT $this WHERE { { SELECT (?x AS ?this) WHERE { ?x ?p ?o } } }",
    ] {
        let message = failure(constraint(query));
        assert!(message.contains("cannot rebind"), "{query}: {message}");
    }
    let message = failure(validator("SELECT $this (2 AS ?min) WHERE { $this ?p ?o }"));
    assert!(message.contains("?min"), "{message}");
    // Another mistake in the query keeps the text of the parser.
    let message = constraint("SELECT $this WHERE { $this ?p }")
        .unwrap_err()
        .to_string();
    assert!(message.contains("parse error"), "{message}");
}
