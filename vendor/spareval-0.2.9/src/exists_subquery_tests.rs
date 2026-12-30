//! A subquery in EXISTS sees the outer row, also for a variable that it does not return
//! (SPARQL 1.1, section 18.6).

use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, GraphName, Literal, NamedNode, Quad, Term, Variable};

fn name(name: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("urn:{name}"))
}

/// The nodes a, b and c with 1, 2 and 3 for p. Of the type C, m has 1 for q and k has 2. The node
/// j has 2 for q too. Only b is a D.
fn data() -> Dataset {
    [
        ("a", "p", Literal::from(1).into()),
        ("b", "p", Literal::from(2).into()),
        ("c", "p", Literal::from(3).into()),
        ("b", "t", Term::from(name("D"))),
        ("m", "t", name("C").into()),
        ("k", "t", name("C").into()),
        ("m", "q", Literal::from(1).into()),
        ("k", "q", Literal::from(2).into()),
        ("j", "q", Literal::from(2).into()),
    ]
    .into_iter()
    .map(|(subject, predicate, object)| {
        Quad::new(
            name(subject),
            name(predicate),
            object,
            GraphName::DefaultGraph,
        )
    })
    .collect()
}

/// The nodes for which the filter is true.
fn nodes(evaluator: &QueryEvaluator, filter: &str) -> String {
    let query = format!("PREFIX : <urn:> SELECT ?s {{ ?s :p ?o FILTER {filter} }} ORDER BY ?s");
    let query = spargebra::SparqlParser::new().parse_query(&query).unwrap();
    let data = data();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    rows.map(|row| match row.unwrap().get("s") {
        Some(Term::NamedNode(node)) => node.as_str().replace("urn:", ""),
        other => panic!("expected a node, not {other:?}"),
    })
    .collect()
}

#[track_caller]
fn check_with(evaluator: &QueryEvaluator, pattern: &str, expected: &str) {
    assert_eq!(
        nodes(evaluator, &format!("EXISTS {{ {pattern} }}")),
        expected,
        "{pattern}"
    );
    let others = ["a", "b", "c"].map(|node| if expected.contains(node) { "" } else { node });
    assert_eq!(
        nodes(evaluator, &format!("NOT EXISTS {{ {pattern} }}")),
        others.concat(),
        "NOT {pattern}"
    );
}

/// The same answer, whatever conditions see.
#[track_caller]
fn check(cases: &[(&str, &str)]) {
    for (pattern, expected) in cases {
        check_with(&QueryEvaluator::new(), pattern, expected);
        let rdflib = QueryEvaluator::new().with_rdflib_exists_conditions();
        check_with(&rdflib, pattern, expected);
    }
}

#[test]
fn a_pattern_in_the_subquery_uses_the_outer_value() {
    check(&[
        ("SELECT ?x { ?x :t :C . ?s :t :D }", "b"),
        ("SELECT ?x { ?x :q ?o }", "ab"),
        ("SELECT DISTINCT ?x { ?x :q ?o }", "ab"),
        ("SELECT ?x { ?x :q ?o } ORDER BY ?x LIMIT 1", "ab"),
        ("SELECT ?x { ?x :q ?o } ORDER BY ?x LIMIT 1 OFFSET 1", "b"),
        ("SELECT ?x { ?x :q+ ?o }", "ab"),
        ("SELECT ?x { ?x :absent* ?o }", "abc"),
        ("SELECT ?x { GRAPH ?g { ?x :q ?o } }", ""),
        (
            "SELECT ?x { { ?x :q ?o } UNION { ?x :t :absent . ?s :t :D } }",
            "ab",
        ),
        (
            "SELECT ?x { ?x :t :C OPTIONAL { ?x :q ?o BIND(1 AS ?h) } FILTER(BOUND(?h)) }",
            "ab",
        ),
    ]);
}

#[test]
fn a_condition_sees_the_outer_value_unless_rdflib_is_asked_for() {
    for (pattern, standard, rdflib) in [
        ("SELECT ?x { ?x :t :C FILTER(?o = 1) }", "a", ""),
        ("SELECT ?x { ?x :q ?o FILTER(?o = 1) }", "a", ""),
        (
            "SELECT ?x { ?x :t :C FILTER(COALESCE(?o, 5) = 5) }",
            "",
            "abc",
        ),
        // For RDFLib ?y has no value, so it can be any.
        ("SELECT ?x { BIND(?o AS ?y) ?x :q ?y }", "ab", "abc"),
        (
            "SELECT ?x { ?x :t :C FILTER EXISTS { ?x :q ?o } }",
            "ab",
            "abc",
        ),
        (
            "SELECT ?x { ?x :t :C FILTER EXISTS { SELECT ?x { ?x :q ?o } } }",
            "ab",
            "abc",
        ),
        // Only the subquery outside returns it.
        (
            "SELECT ?x ?o { ?x :t :C { SELECT ?x { ?x :q ?o FILTER(?o = 1) } } }",
            "a",
            "",
        ),
    ] {
        check_with(&QueryEvaluator::new(), pattern, standard);
        let evaluator = QueryEvaluator::new().with_rdflib_exists_conditions();
        check_with(&evaluator, pattern, rdflib);
    }
    check(&[("SELECT ?x { ?x :t :C } ORDER BY ?o", "abc")]);
}

#[test]
fn for_rdflib_exists_sees_the_outer_row_if_the_row_of_the_subquery_has_nothing_else() {
    let evaluator = QueryEvaluator::new().with_rdflib_exists_conditions();
    for (pattern, rdflib) in [
        ("SELECT ?s { ?s :p ?o FILTER EXISTS { ?x :q ?o } }", "ab"),
        ("SELECT ?s { FILTER EXISTS { ?x :q ?o } }", "ab"),
        // ?s is returned, and hiding it would leave nothing too.
        (
            "SELECT ?s { ?s :p ?o FILTER(EXISTS { ?x :q ?o } && ?s != :a) }",
            "b",
        ),
        // The row has a value of the subquery itself.
        ("SELECT ?s { ?s :p ?v FILTER EXISTS { ?x :q ?o } }", "abc"),
        (
            "SELECT ?s { ?s :p ?o VALUES ?v { 1 } FILTER EXISTS { ?x :q ?o } }",
            "abc",
        ),
        // A comparison never sees it.
        ("SELECT ?s { ?s :p ?o FILTER(?o = 1) }", ""),
    ] {
        check_with(&evaluator, pattern, rdflib);
    }
}

#[test]
fn a_condition_sees_an_outer_value_that_the_subquery_returns() {
    check(&[
        ("SELECT ?o { FILTER(?o = 1) }", "a"),
        ("SELECT ?x ?o { ?x :t :C FILTER(?o = 1) }", "a"),
        ("SELECT ?x ?o { ?x :q ?o FILTER(?o = 1) }", "a"),
        ("SELECT ?x ?o { ?x :t :C FILTER EXISTS { ?x :q ?o } }", "ab"),
    ]);
}

#[test]
fn a_group_uses_the_outer_value() {
    check(&[
        ("SELECT ?x (COUNT(*) AS ?n) { ?x :q ?o } GROUP BY ?x", "ab"),
        ("SELECT ?x { ?x :q ?z } GROUP BY ?x ?o HAVING(?o = 1)", "a"),
        (
            "SELECT (COUNT(?o) AS ?n) { ?x :q ?o } HAVING(COUNT(?o) > 1)",
            "b",
        ),
        (
            "SELECT (COUNT(*) AS ?n) { ?x :q ?o } HAVING(COUNT(*) = 0)",
            "c",
        ),
        // Two nodes are a C.
        (
            "SELECT (SUM(?o) AS ?n) { ?x :t :C } HAVING(SUM(?o) = 4)",
            "b",
        ),
        (
            "SELECT (COUNT(DISTINCT ?o) AS ?n) { ?x :t :C } HAVING(COUNT(DISTINCT ?o) = 1)",
            "abc",
        ),
    ]);
}

#[test]
fn nested_subqueries_use_the_outer_value() {
    check(&[
        ("SELECT ?x { ?x :t ?c { SELECT ?x { ?x :q ?o } } }", "ab"),
        ("SELECT ?x { ?x :t ?c { SELECT ?x ?o { ?x :q ?o } } }", "ab"),
        ("SELECT ?x { ?x :t ?c { SELECT ?c ?o { ?x :q ?o } } }", "ab"),
    ]);
}

#[test]
fn a_value_that_the_subquery_gives_itself_must_fit() {
    check(&[
        ("SELECT ?x { VALUES ?o { 2 } ?x :q ?o }", "b"),
        ("SELECT ?x { BIND(2 AS ?o) ?x :q ?o }", "b"),
        // No pattern uses this value, so nothing compares it.
        ("SELECT ?x { ?x :q ?z BIND(?z AS ?o) }", "abc"),
        ("SELECT ?x { ?x :t :C { ?x :q ?z BIND(?z AS ?o) } }", "abc"),
    ]);
}

#[test]
fn minus_only_shares_what_both_sides_use() {
    check(&[
        ("SELECT ?x { ?x :t :C MINUS { ?x :q ?o } }", "abc"),
        ("SELECT ?x { ?x :t :C MINUS { ?y :q ?o } }", "abc"),
        ("SELECT ?x { ?x :q ?o MINUS { ?y :t :C } }", "ab"),
        ("SELECT ?x { ?x :q ?o MINUS { ?x :t :C } }", "b"),
    ]);
}

#[test]
fn a_subquery_outside_exists_does_not_see_the_row() {
    let query = "PREFIX : <urn:> SELECT ?s { ?s :p ?o { SELECT ?x { ?x :t :C . ?s :t :D } } }";
    let query = spargebra::SparqlParser::new().parse_query(query).unwrap();
    let data = data();
    let QueryResults::Solutions(rows) = QueryEvaluator::new()
        .prepare(&query)
        .execute(&data)
        .unwrap()
    else {
        panic!("expected SELECT solutions")
    };
    // Every one of the three rows with both nodes of the type C.
    assert_eq!(rows.count(), 6);
}

#[test]
fn a_substituted_variable_still_has_its_value() {
    let data = data();
    for (node, expected) in [("a", 0), ("b", 1)] {
        let query = "PREFIX : <urn:> SELECT ?s ?o { ?s :p ?o \
            FILTER EXISTS { SELECT ?x { ?x :t :C . ?s :t :D . ?j :q ?o } } }";
        let query = spargebra::SparqlParser::new().parse_query(query).unwrap();
        let QueryResults::Solutions(rows) = QueryEvaluator::new()
            .prepare(&query)
            .substitute_variable(Variable::new_unchecked("s"), name(node))
            .execute(&data)
            .unwrap()
        else {
            panic!("expected SELECT solutions")
        };
        assert_eq!(rows.count(), expected, "{node}");
    }
}

#[test]
fn queries_in_the_order_of_rdflib_answer_as_before() {
    let evaluator = QueryEvaluator::new().with_initial_bindings([]);
    for (pattern, expected) in [
        ("SELECT ?x { ?x :t :C . ?s :t :D }", "b"),
        ("SELECT ?x { ?x :q ?o }", "ab"),
        // RDFLib's conditions do not see the outer value.
        ("SELECT ?x { ?x :t :C FILTER(?o = 1) }", ""),
    ] {
        let filter = format!("EXISTS {{ {pattern} }}");
        assert_eq!(nodes(&evaluator, &filter), expected, "{pattern}");
    }
}
