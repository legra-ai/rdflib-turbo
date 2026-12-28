//! What SHACL 1.0, appendix A, asks of the variables that a constraint query gets from outside.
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

#[test]
fn a_subquery_returns_every_prebound_variable_that_it_uses() {
    for (query, missing) in [
        (
            "SELECT $this WHERE { { SELECT $this WHERE { $this ?p $min } } }",
            "$min",
        ),
        (
            "SELECT $this WHERE { { SELECT $min WHERE { ?s ?p $min } } }",
            "$this",
        ),
        (
            "ASK { { SELECT $this $min WHERE { $this ?p $value } } }",
            "$value",
        ),
        (
            "ASK { { SELECT $this $value WHERE { $this ?p $value, $min } } }",
            "$min",
        ),
        (
            "ASK { FILTER EXISTS { SELECT $this $value WHERE { $this ?p $value, $min } } }",
            "$min",
        ),
    ] {
        let message = failure(validator(query));
        assert!(message.contains("nested SELECT"), "{query}: {message}");
        assert!(message.contains(missing), "{query}: {message}");
    }
    let message = failure(constraint(
        "SELECT $this WHERE { { SELECT ?o WHERE { $this ?p ?o } } }",
    ));
    assert!(message.contains("$this"), "{message}");
}

/// A subquery uses a variable wherever it mentions it, also in a subquery of its own.
#[test]
fn every_mention_in_a_subquery_counts() {
    for inside in [
        "$this ?p ?o FILTER (?o > $min)",
        "$this ?p ?o BIND ($min + 1 AS ?x)",
        "$this ?p ?o FILTER EXISTS { ?s ?q $min }",
        "$this ?p ?o OPTIONAL { ?s ?q ?r FILTER (?r = $min) }",
        "$this ?p ?o . ?s ?q <<( ?a ?b $min )>>",
        "$this $min ?o",
        "$this ?p ?o GRAPH $min { ?s ?q ?r }",
        "$this ?p ?o { SELECT $this $min WHERE { $this ?p $min } }",
    ] {
        let query = format!("SELECT $this WHERE {{ {{ SELECT $this WHERE {{ {inside} }} }} }}");
        let message = failure(validator(&query));
        assert!(message.contains("$min"), "{query}: {message}");
    }
    for modifier in [
        "ORDER BY $min",
        "GROUP BY $this $min",
        "GROUP BY $this HAVING (COUNT(?o) > $min)",
    ] {
        let query = format!(
            "SELECT $this WHERE {{ {{ SELECT $this WHERE {{ $this ?p ?o }} {modifier} }} }}"
        );
        let message = failure(validator(&query));
        assert!(message.contains("$min"), "{query}: {message}");
    }
}

/// The letter of the appendix asks for these variables too. A subquery that does not mention
/// them has the same result either way.
#[test]
fn a_subquery_leaves_out_what_it_does_not_use() {
    for query in [
        "SELECT $this WHERE { { SELECT $this (COUNT(?o) AS ?n) WHERE { $this ?p ?o } GROUP BY $this } FILTER (?n > $min) }",
        "SELECT $this WHERE { { SELECT $this ?o WHERE { $this ?p ?o } } FILTER (?o > $min) }",
        "ASK { { SELECT $this ?o WHERE { $this ?p ?o } } FILTER (?o > $min && ?o < $value) }",
    ] {
        validator(query).unwrap();
    }
    // $this has to be returned always.
    let message = failure(validator(
        "SELECT $this WHERE { { SELECT ?o WHERE { ?s ?p ?o } } }",
    ));
    assert!(message.contains("$this"), "{message}");
}

#[test]
fn the_shapes_graph_and_the_shape_are_optional_in_a_subquery() {
    for query in [
        "SELECT $this WHERE { { SELECT $this $min WHERE { $this ?p $min } } }",
        "ASK { { SELECT $this $value $min WHERE { $this ?p $value } } }",
    ] {
        validator(query).unwrap();
    }
    constraint("SELECT $this WHERE { { SELECT $this WHERE { $this ?p ?o } } }").unwrap();
    // A star returns $this, as the pattern has it.
    constraint("SELECT $this WHERE { { SELECT * WHERE { $this ?p ?o } } }").unwrap();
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
    let message = failure(constraint("SELECT $this WHERE { $this ?p }"));
    assert!(message.contains("parse error"), "{message}");
}
