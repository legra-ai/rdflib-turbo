//! Paths of length zero: SPARQL 1.1, sections 9.1 and 18.4.

use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, GraphName, Literal, NamedNode, Quad, Term, Variable};

fn data() -> Dataset {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    [("p", 4), ("q", 3)]
        .into_iter()
        .flat_map(|(predicate, last)| (1..=last).map(move |value| (predicate, value)))
        .map(|(predicate, value)| {
            let value = Literal::from(value);
            Quad::new(name("x"), name(predicate), value, GraphName::DefaultGraph)
        })
        .collect()
}

fn rows(evaluator: &QueryEvaluator, query: &str) -> Vec<String> {
    let query = spargebra::SparqlParser::new().parse_query(query).unwrap();
    let data = data();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    let mut rows = rows
        .map(|row| {
            let mut row = row
                .unwrap()
                .iter()
                .map(|(name, term)| match term {
                    Term::Literal(value) => format!("{}={}", name.as_str(), value.value()),
                    term => format!("{}={term}", name.as_str()),
                })
                .collect::<Vec<_>>();
            row.sort_unstable();
            row.join(" ")
        })
        .collect::<Vec<_>>();
    rows.sort_unstable();
    rows
}

fn given(name: &str, value: i32) -> QueryEvaluator {
    let name = Variable::new_unchecked(name);
    QueryEvaluator::new().with_initial_bindings([(name, Term::from(Literal::from(value)))])
}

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

/// The number of rows of `GRAPH graph { pattern }` in a dataset with the graphs g and h.
fn rows_in(graph: &str, pattern: &str) -> usize {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    let data = ["g", "h"]
        .map(|graph| Quad::new(name("x"), name("p"), name(graph), name(graph)))
        .into_iter()
        .collect::<Dataset>();
    let query = spargebra::SparqlParser::new()
        .parse_query(&format!("SELECT * {{ GRAPH {graph} {{ {pattern} }} }}"))
        .unwrap();
    let evaluator = QueryEvaluator::new();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    rows.count()
}

#[test]
fn a_fixed_term_reaches_itself_in_every_named_graph() {
    for (pattern, expected) in [
        ("<urn:absent> <urn:p>* ?o", 2),
        ("?o <urn:p>? <urn:absent>", 2),
        ("<urn:absent> <urn:p>* <urn:absent>", 2),
        ("<urn:g> <urn:p>* ?o", 2),
        ("<urn:x> <urn:p>* ?o", 4),
    ] {
        assert_eq!(rows_in("?graph", pattern), expected, "{pattern}");
    }
}

#[test]
fn a_graph_that_does_not_exist_has_no_paths() {
    for pattern in [
        "<urn:x> <urn:p>* <urn:x>",
        "<urn:absent> <urn:p>* ?o",
        "?o <urn:p>? <urn:absent>",
        "<urn:absent> <urn:p>? <urn:absent>",
    ] {
        assert_eq!(rows_in("<urn:g>", pattern), 1, "{pattern}");
        assert_eq!(rows_in("<urn:absent>", pattern), 0, "{pattern}");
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
