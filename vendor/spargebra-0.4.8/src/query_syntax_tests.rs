//! Valid queries of the W3C test suites that the parser refused.

use crate::SparqlParser;

fn accepts(query: &str) -> bool {
    SparqlParser::new().parse_query(query).is_ok()
}

#[test]
fn booleans_can_be_written_in_capitals() {
    let expected = SparqlParser::new()
        .parse_query("SELECT * { ?s ?p true, false FILTER(true) }")
        .unwrap();
    let written = SparqlParser::new()
        .parse_query("SELECT * { ?s ?p TRUE, False FILTER(tRUE) }")
        .unwrap();
    assert_eq!(written, expected);
    assert!(accepts("PREFIX true: <urn:> SELECT * { ?s ?p true:x }"));
}

#[test]
fn queries_without_select_can_have_groups() {
    for query in [
        "CONSTRUCT { ?s <urn:rank> ?rank } WHERE { ?s ?p ?o } GROUP BY ?s VALUES (?s ?rank) { (1 1) }",
        "CONSTRUCT WHERE { ?s ?p ?o } GROUP BY ?s",
        "ASK { ?s ?p ?o } GROUP BY ?s HAVING(COUNT(*) > 1)",
        "DESCRIBE * { ?s ?p ?o } GROUP BY ?s",
    ] {
        assert!(accepts(query), "{query}");
    }
    assert!(!accepts("SELECT * { ?s ?p ?o } GROUP BY ?s"));
}

#[test]
fn a_select_expression_sees_the_earlier_ones() {
    assert!(accepts(
        "SELECT (COUNT(?v) AS ?count) (?count + 1 AS ?next) { ?s ?p ?v }"
    ));
    for query in [
        "SELECT (?count + 1 AS ?next) (COUNT(?v) AS ?count) { ?s ?p ?v }",
        "SELECT (COUNT(?v) AS ?count) (SUM(?v) AS ?count) { ?s ?p ?v }",
        "SELECT (COUNT(?v) AS ?count) (?v + 1 AS ?next) { ?s ?p ?v }",
    ] {
        assert!(!accepts(query), "{query}");
    }
}

#[test]
fn having_takes_a_sample_of_a_variable_that_is_no_key() {
    // SPARQL 1.1, 18.2.4.1.
    let parse = |query: &str| SparqlParser::new().parse_query(query).unwrap().to_string();
    let written = parse("SELECT ?s { ?s ?p ?v } GROUP BY ?s HAVING(?v > 1 && BOUND(?v) && ?s = 1)");
    assert_eq!(written.matches("SAMPLE(?v)").count(), 1, "{written}");
    assert!(!written.contains("SAMPLE(?s)"), "{written}");
    let without_group = parse("SELECT ?s { ?s ?p ?v } HAVING(?v > 1)");
    assert!(!without_group.contains("SAMPLE"), "{without_group}");
}

#[test]
fn having_takes_a_sample_of_a_given_variable_only_as_rdflib_does() {
    let query = "SELECT (COUNT(?v) AS ?n) { ?s ?p ?v } HAVING(COUNT(?v) < ?min)";
    let parser = SparqlParser::new().with_external_variable(oxrdf::Variable::new_unchecked("min"));
    let written = parser.clone().parse_query(query).unwrap().to_string();
    assert!(!written.contains("SAMPLE"), "{written}");
    let written = parser.with_rdflib_query_context().parse_query(query);
    assert!(written.unwrap().to_string().contains("SAMPLE(?min)"));
}

#[test]
fn a_select_with_groups_can_use_a_given_variable() {
    let given = oxrdf::Variable::new_unchecked("max");
    let query = "SELECT ?s ((COUNT(?v) - ?max) AS ?d) { ?s ?p ?v } GROUP BY ?s";
    assert!(!accepts(query));
    let parser = SparqlParser::new().with_external_variable(given.clone());
    assert!(parser.parse_query(query).is_ok());
    // RDFLib lets a SELECT give the name a new value.
    let query = "SELECT (COUNT(?v) AS ?max) { ?s ?p ?v }";
    let parser = SparqlParser::new().with_external_variable(given);
    assert!(parser.clone().parse_query(query).is_err());
    assert!(
        parser
            .with_rdflib_query_context()
            .parse_query(query)
            .is_ok()
    );
}
