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
