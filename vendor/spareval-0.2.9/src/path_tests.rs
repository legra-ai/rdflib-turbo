//! Paths of length zero: SPARQL 1.1, sections 9.1 and 18.4.

use crate::variable_scope_tests::{given, rows};
use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, NamedNode, Quad, Variable};

fn count(query: &str) -> usize {
    rows(&QueryEvaluator::new(), query).len()
}

#[test]
fn a_fixed_term_reaches_itself_without_being_in_the_graph() {
    let itself = ["o=<urn:absent>"];
    for path in [
        "<urn:p>*",
        "<urn:p>?",
        "(<urn:p>|<urn:q>)*",
        "^<urn:p>*",
        "(<urn:p>?/<urn:q>?)*",
    ] {
        for query in [
            format!("SELECT * {{ <urn:absent> {path} ?o }}"),
            format!("SELECT * {{ ?o {path} <urn:absent> }}"),
        ] {
            assert_eq!(rows(&QueryEvaluator::new(), &query), itself, "{query}");
        }
        assert_eq!(
            count(&format!("SELECT * {{ <urn:absent> {path} <urn:absent> }}")),
            1
        );
        assert_eq!(
            count(&format!("SELECT * {{ <urn:absent> {path} <urn:other> }}")),
            0
        );
    }
    assert_eq!(count("SELECT * { <urn:absent> <urn:p>+ ?o }"), 0);
    assert_eq!(count("SELECT * { 7 <urn:p>* ?o }"), 1);
    // A sequence is a join over a variable, which starts at the nodes of the graph (18.2.2.4).
    assert_eq!(count("SELECT * { <urn:absent> <urn:p>*/<urn:q>? ?o }"), 0);
    assert_eq!(
        count("SELECT * { <urn:absent> <urn:p>*/<urn:q>? <urn:absent> }"),
        1
    );
}

#[test]
fn variables_start_at_the_nodes_of_the_graph() {
    assert_eq!(count("SELECT * { ?s <urn:p>* ?o }"), 9);
    assert_eq!(
        count("SELECT * { VALUES ?s { <urn:absent> } ?s <urn:p>* ?o }"),
        0
    );
    // A given value takes the place of the variable.
    assert_eq!(
        rows(&given("s", 7), "SELECT ?s { ?s <urn:p>* ?o }"),
        ["s=7"]
    );
}

#[test]
fn a_path_between_two_fixed_terms_gives_one_row_for_each_graph() {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    let data = [("a", "g"), ("b", "g"), ("a", "h")]
        .map(|(object, graph)| Quad::new(name("b"), name("p"), name(object), name(graph)))
        .into_iter()
        .collect::<Dataset>();
    assert_eq!(rows_in_graphs(&data, "<urn:b> <urn:p>+ <urn:a>"), 2);
}

fn rows_in_graphs(data: &Dataset, pattern: &str) -> usize {
    let query = spargebra::SparqlParser::new()
        .parse_query(&format!("SELECT * {{ GRAPH ?graph {{ {pattern} }} }}"))
        .unwrap();
    let evaluator = QueryEvaluator::new();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    rows.count()
}

#[test]
fn a_fixed_term_reaches_itself_in_every_named_graph() {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    let data = ["g", "h"]
        .map(|graph| Quad::new(name("x"), name("p"), name(graph), name(graph)))
        .into_iter()
        .collect::<Dataset>();
    for (pattern, expected) in [
        ("<urn:absent> <urn:p>* ?o", 2),
        ("?o <urn:p>? <urn:absent>", 2),
        ("<urn:absent> <urn:p>* <urn:absent>", 2),
        ("<urn:g> <urn:p>* ?o", 2),
        ("<urn:x> <urn:p>* ?o", 4),
    ] {
        assert_eq!(rows_in_graphs(&data, pattern), expected, "{pattern}");
    }
}

#[test]
fn exists_puts_the_outer_row_into_a_path() {
    let outer = "VALUES ?x { <urn:absent> }";
    for (group, expected) in [
        ("?x <urn:p>* ?o", 1),
        ("?o <urn:p>? ?x", 1),
        ("?x <urn:p>* ?x", 1),
        ("?x <urn:p>+ ?o", 0),
        ("{ SELECT ?x { ?x <urn:p>* ?o } }", 1),
        ("FILTER EXISTS { ?x <urn:p>* ?o }", 1),
        // Only a join inside the EXISTS gives this value.
        ("VALUES ?z { <urn:absent> } ?z <urn:p>* ?o", 0),
    ] {
        for evaluator in [QueryEvaluator::new(), given("unused", 7)] {
            let query = format!("SELECT ?x {{ {outer} FILTER EXISTS {{ {group} }} }}");
            assert_eq!(rows(&evaluator, &query).len(), expected, "{query}");
        }
    }
    // The path sees ?x also in a subquery that does not return it.
    let hidden = "SELECT ?x { VALUES ?x { <urn:absent> } \
        FILTER EXISTS { { SELECT ?o { ?x <urn:p>* ?o FILTER(?o = <urn:absent>) } } } }";
    assert_eq!(count(hidden), 1);
}

#[test]
fn a_substituted_variable_reaches_itself_like_a_term() {
    let (absent, data) = (NamedNode::new_unchecked("urn:absent"), Dataset::new());
    for (pattern, expected) in [
        ("?x <urn:p>* ?o", 1),
        ("?o <urn:p>? ?x", 1),
        ("{ ?x (<urn:p>|<urn:q>)* ?x }", 1),
        ("FILTER EXISTS { ?x <urn:p>* ?o }", 1),
        ("FILTER NOT EXISTS { ?x <urn:p>* ?x }", 0),
        ("?x <urn:p>+ ?o", 0),
    ] {
        let query = spargebra::SparqlParser::new()
            .parse_query(&format!("SELECT ?x ?o {{ {pattern} }}"))
            .unwrap();
        let evaluator = QueryEvaluator::new();
        let results = evaluator
            .prepare(&query)
            .substitute_variable(Variable::new_unchecked("x"), absent.clone())
            .execute(&data)
            .unwrap();
        let QueryResults::Solutions(rows) = results else {
            panic!("expected SELECT solutions")
        };
        assert_eq!(rows.count(), expected, "{pattern}");
    }
}
