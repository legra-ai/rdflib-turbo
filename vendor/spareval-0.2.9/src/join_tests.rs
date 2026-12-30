//! Joins in the order of RDFLib, where the right side starts with the values of the left row.
use crate::{QueryEvaluationError, QueryEvaluator, QueryResults, QuerySolutionIter};
use oxrdf::{Dataset, GraphName, NamedNode, Quad, Term, Variable};
use spargebra::algebra::GraphPattern;
use spargebra::term::{GraphNamePattern, QuadPattern};
use spargebra::{Query, SparqlParser};
use std::iter::once;
use std::sync::Arc;

fn iri(name: &str) -> NamedNode {
    NamedNode::new(format!("urn:{name}")).unwrap()
}

/// The rows of a query over the graphs g1 and g2, with initial values as RDFLib uses them.
fn rows(pattern: &str, given: &[(&str, &str)]) -> Result<Vec<String>, QueryEvaluationError> {
    let query = SparqlParser::new()
        .with_rdflib_query_context()
        .parse_query(&format!("PREFIX : <urn:> SELECT ?g ?s ?n {{ {pattern} }}"))
        .unwrap();
    let data = [("g1", "b"), ("g2", "c")]
        .map(|(graph, node)| Quad::new(iri(node), iri("p"), iri(node), iri(graph)))
        .into_iter()
        .chain(once(Quad::new(
            iri("a"),
            iri("p"),
            iri("a"),
            GraphName::DefaultGraph,
        )))
        .collect::<Dataset>();
    let given = given
        .iter()
        .map(|(name, value)| (Variable::new(*name).unwrap(), Term::from(iri(value))));
    let evaluator = QueryEvaluator::new()
        .with_default_service_handler(Failing)
        .with_initial_bindings(given);
    let QueryResults::Solutions(solutions) = evaluator.prepare(&query).execute(&data)? else {
        panic!("expected SELECT solutions")
    };
    let mut rows = solutions
        .map(|row| {
            let row = row?;
            let text = ["g", "s", "n"].map(|name| {
                row.get(name)
                    .map_or_else(|| "-".to_owned(), |term| term.to_string())
            });
            Ok(text.join(" ").replace("<urn:", "").replace('>', ""))
        })
        .collect::<Result<Vec<_>, QueryEvaluationError>>()?;
    rows.sort();
    Ok(rows)
}

/// A service that answers with one error.
struct Failing;

impl crate::DefaultServiceHandler for Failing {
    type Error = QueryEvaluationError;

    fn handle(
        &self,
        _: &NamedNode,
        _: &GraphPattern,
        _: Option<&oxiri::Iri<String>>,
    ) -> Result<QuerySolutionIter<'static>, Self::Error> {
        Ok(QuerySolutionIter::new(
            Arc::from([]),
            once(Err(QueryEvaluationError::Service("no answer".into()))),
        ))
    }
}

#[test]
fn a_nested_group_with_another_value_gives_no_row() {
    let named = "GRAPH ?g { ?s :p ?o }";
    for (group, given, expected) in [
        ("{ BIND(:g1 AS ?g) }", None, vec!["g1 b -"]),
        ("{ BIND(:zz AS ?g) }", None, vec![]),
        ("{ SELECT ?g { BIND(:g1 AS ?g) } }", None, vec!["g1 b -"]),
        ("{ SELECT ?g { BIND(:zz AS ?g) } }", None, vec![]),
        // A value that only one side has is filled in.
        ("{ BIND(:x AS ?n) }", None, vec!["g1 b x", "g2 c x"]),
        ("{ BIND(:g1 AS ?g) }", Some(("g", "g1")), vec!["g1 b -"]),
        ("{ BIND(:g1 AS ?g) }", Some(("other", "x")), vec!["g1 b -"]),
        // A query of RDFLib keeps the initial value and the row.
        ("{ BIND(:g1 AS ?g) }", Some(("g", "g2")), vec!["g2 c -"]),
        (
            "{ BIND(:x AS ?n) }",
            Some(("n", "y")),
            vec!["g1 b y", "g2 c y"],
        ),
        // A variable of the outer row is not certain to have a value inside, so the join does not
        // compare, unless the variable has an initial value.
        ("{ BIND(?s AS ?g) }", None, vec!["g1 b -", "g2 c -"]),
        ("{ BIND(?to AS ?g) }", None, vec!["g1 b -", "g2 c -"]),
        ("{ BIND(?to AS ?g) }", Some(("to", "g1")), vec!["g1 b -"]),
        (
            "OPTIONAL { BIND(:zz AS ?g) }",
            None,
            vec!["g1 b -", "g2 c -"],
        ),
    ] {
        let found = rows(&format!("{named} {group}"), given.as_slice()).unwrap();
        assert_eq!(found, expected, "{group} {given:?}");
    }
    // An update also leaves out a row that contradicts an initial value.
    let query = SparqlParser::new()
        .with_rdflib_query_context()
        .parse_query("SELECT * { ?s <urn:p> ?o { BIND(<urn:b> AS ?to) } }")
        .unwrap();
    let Query::Select { pattern, .. } = query else {
        panic!("expected a SELECT")
    };
    let data = once(Quad::new(
        iri("a"),
        iri("p"),
        iri("a"),
        GraphName::DefaultGraph,
    ));
    let data = data.collect::<Dataset>();
    for (value, changes) in [("b", 1), ("c", 0)] {
        let evaluator = QueryEvaluator::new()
            .with_initial_bindings([(Variable::new("to").unwrap(), Term::from(iri(value)))]);
        let insert = vec![QuadPattern {
            subject: iri("a").into(),
            predicate: iri("q").into(),
            object: iri("a").into(),
            graph_name: GraphNamePattern::DefaultGraph,
        }];
        let found = evaluator
            .prepare_delete_insert(Vec::new(), insert, None, None, &pattern)
            .execute(&data)
            .unwrap();
        assert_eq!(found.count(), changes, "{value}");
    }
}

#[test]
fn an_error_of_the_nested_group_is_not_dropped() {
    let error = rows(
        "GRAPH ?g { ?s :p ?o } { BIND(:zz AS ?g) SERVICE :x { ?a ?b ?c } }",
        &[],
    );
    assert!(error.is_err());
}

#[test]
fn a_value_from_outside_an_optional_or_minus_is_not_compared_in_it() {
    // Only the joins of the inner pattern itself count there: the value of ?n outside joins later.
    let outer = "GRAPH :g1 { ?s :p ?s } BIND(:x AS ?n)";
    let other = "{ BIND(:zz AS ?n) }";
    let inner = format!("GRAPH :g1 {{ ?s :p ?s }} {other}");
    for (pattern, expected) in [
        // MINUS removes the row of the OPTIONAL, so ?g stays without a value.
        (
            format!("{outer} OPTIONAL {{ GRAPH ?g {{ ?s :p ?s }} MINUS {{ {inner} }} }}"),
            "- b x",
        ),
        // The inner OPTIONAL has a match, so its row has ?n = :zz and does not join.
        (
            format!("{outer} OPTIONAL {{ GRAPH ?g {{ ?s :p ?s }} OPTIONAL {{ {inner} }} }}"),
            "g1 b x",
        ),
        // The inner MINUS leaves nothing over that the outer one can remove.
        (
            format!("{outer} MINUS {{ ?s :p ?s MINUS {{ {inner} }} }}"),
            "- b x",
        ),
    ] {
        for given in [&[][..], &[("other", "x")]] {
            assert_eq!(rows(&pattern, given).unwrap(), [expected], "{pattern}");
        }
    }
}

#[test]
fn an_unused_initial_value_does_not_make_minus_remove_more_after_a_comparison() {
    let given = &[("unused", "x")][..];
    let nested = "MINUS { ?z :p ?s { BIND(:zz AS ?s) } }";
    for (pattern, expected) in [
        // The inner MINUS removes nothing, so its left side is still there. It shares no
        // variable with the outer row.
        (
            format!("?s :p ?s MINUS {{ GRAPH :g1 {{ ?o :p ?o }} {nested} }}"),
            1,
        ),
        (
            format!("?s :p ?s MINUS {{ GRAPH :g1 {{ ?s :p ?s }} {nested} }}"),
            1,
        ),
        // RDFLib shares every initial value in an ordinary MINUS.
        ("?s :p ?s MINUS { GRAPH :g1 { ?o :p ?o } }".to_owned(), 0),
    ] {
        assert_eq!(rows(&pattern, given).unwrap().len(), expected, "{pattern}");
    }
    let both =
        format!("?s :p ?s MINUS {{ GRAPH :g1 {{ ?o :p ?o }} BIND(?unused AS ?n) {nested} }}");
    assert_eq!(rows(&both, given).unwrap().len(), 1, "{both}");
}

#[test]
fn a_value_of_the_outer_row_does_not_make_minus_remove_more_after_a_comparison() {
    let nested = "MINUS { ?z :p ?w { BIND(:zz AS ?w) } }";
    for (inner, expected) in [
        // Only the outer row has ?o, so the two sides of the outer MINUS share nothing.
        (format!("MINUS {{ GRAPH :g1 {{ ?w :p ?w }} {nested} }}"), 1),
        // RDFLib shares the values of the outer row in an ordinary MINUS.
        ("MINUS { GRAPH :g1 { ?w :p ?w } }".to_owned(), 0),
        // These cannot give another value, so nothing changes for them.
        (
            "MINUS { GRAPH :g1 { ?w :p ?w { SELECT ?w { ?w :p ?w } } } }".to_owned(),
            0,
        ),
        (
            "MINUS { GRAPH :g1 { ?w :p ?w { ?w :p ?z } } }".to_owned(),
            0,
        ),
        // This group sees ?z of the row beside it, so its join does not compare either.
        (
            "MINUS { ?o :p ?o OPTIONAL { ?z :p ?n { BIND(IF(BOUND(?z), :zz, 1) AS ?n) } } }"
                .to_owned(),
            0,
        ),
    ] {
        let pattern = format!(
            "?o :p ?o OPTIONAL {{ GRAPH :g1 {{ ?s :p ?s }} {inner} BIND(1 AS ?hit) }} FILTER(BOUND(?hit))"
        );
        assert_eq!(rows(&pattern, &[]).unwrap().len(), expected, "{pattern}");
    }
}

#[test]
fn minus_in_optional_compares_with_the_nested_value_and_not_with_the_outer_one() {
    // The right side has the row ?n = :b, ?s = :b, also if the row before OPTIONAL has ?n = :c.
    for other in ["BIND(:b AS ?n)", "SELECT ?n { BIND(:b AS ?n) }"] {
        let pattern = format!(
            "GRAPH :g2 {{ ?n :p ?n }} OPTIONAL {{ GRAPH :g1 {{ ?s :p ?s }} \
             MINUS {{ GRAPH :g1 {{ ?n :p ?s }} {{ {other} }} }} }}"
        );
        assert_eq!(rows(&pattern, &[]).unwrap(), ["- - c"], "{pattern}");
    }
}

#[test]
fn minus_in_optional_finds_the_rows_of_every_graph() {
    // Only g1 has the row that MINUS needs. The row before OPTIONAL can be of the other graph.
    let pattern = "GRAPH ?g { ?n :p ?n } OPTIONAL { GRAPH :g1 { ?s :p ?s } \
        MINUS { GRAPH ?g { ?k :p ?s } { BIND(:b AS ?k) } } }";
    assert_eq!(rows(pattern, &[]).unwrap(), ["g1 - b", "g2 - c"]);
}

#[test]
fn minus_in_optional_does_not_see_the_outer_value_in_an_expression() {
    let nested = "GRAPH :g1 { ?k :p ?s } { BIND(:b AS ?k) }";
    for minus in [
        format!("{nested} BIND(?n AS ?m) FILTER(BOUND(?m))"),
        format!("{{ {nested} }} FILTER(?n = :c)"),
    ] {
        let pattern = format!(
            "GRAPH ?g {{ ?n :p ?n }} OPTIONAL {{ GRAPH :g1 {{ ?s :p ?s }} MINUS {{ {minus} }} }}"
        );
        assert_eq!(
            rows(&pattern, &[]).unwrap(),
            ["g1 b b", "g2 b c"],
            "{minus}"
        );
    }
}

#[test]
fn minus_in_a_subquery_that_sees_the_outer_row_does_not_remove_more() {
    // The subquery should count the rows of every ?n, so never 0. It only sees those of one.
    let pattern = "GRAPH ?g { ?n :p ?n } OPTIONAL { SELECT (COUNT(*) AS ?s) { GRAPH ?h { ?n :p ?v } \
        MINUS { GRAPH :g2 { ?w :p ?v } \
            MINUS { GRAPH ?i { ?n :p ?n } { SELECT ?n { BIND(:b AS ?n) } } } } } }";
    let rows = rows(pattern, &[]).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.contains("\"1\"")), "{rows:?}");
}

#[test]
fn an_update_evaluates_a_nested_group_without_the_outer_row() {
    let data = [("a", "b"), ("c", "d")]
        .map(|(from, to)| Quad::new(iri(from), iri("p"), iri(to), GraphName::DefaultGraph))
        .into_iter()
        .collect::<Dataset>();
    let changed = |pattern: &str| {
        let query = SparqlParser::new()
            .with_rdflib_query_context()
            .parse_query(&format!(
                "PREFIX : <urn:> SELECT * {{ ?y :p ?x {pattern} }}"
            ))
            .unwrap();
        let evaluator = QueryEvaluator::new().with_initial_bindings([]);
        let QueryResults::Solutions(found) = evaluator.prepare(&query).execute(&data).unwrap()
        else {
            panic!("expected SELECT solutions")
        };
        let found = found.map(Result::unwrap).count();
        let Query::Select { pattern, .. } = query else {
            panic!("expected a SELECT")
        };
        let insert = vec![QuadPattern {
            subject: Variable::new("y").unwrap().into(),
            predicate: iri("new").into(),
            object: iri("a").into(),
            graph_name: GraphNamePattern::DefaultGraph,
        }];
        let evaluator = QueryEvaluator::new().with_initial_bindings([]);
        let changes = evaluator
            .prepare_delete_insert(Vec::new(), insert, None, None, &pattern)
            .execute(&data)
            .unwrap();
        (changes.map(Result::unwrap).count(), found)
    };
    let absent = "FILTER(!BOUND(?hit))";
    // How many rows an update uses, and how many a query with the same pattern finds.
    for (group, expected) in [
        ("{ BIND(COALESCE(?none, :c) AS ?y) }", (1, 2)),
        ("{ BIND(:c AS ?z) FILTER(BOUND(?x)) }", (0, 2)),
        ("{ FILTER(BOUND(?y)) }", (0, 2)),
        // The OPTIONAL finds b on its own, and nothing with the ?x of the other row.
        ("{ OPTIONAL { :a :p ?x } }", (1, 2)),
        // The first OPTIONAL gives no ?w, so the second one reads every :p.
        (
            "{ ?y :p ?v OPTIONAL { :zz :p ?w } OPTIONAL { ?w :p ?x FILTER(?x = :b) } }",
            (1, 1),
        ),
        ("{ ?y :p ?v OPTIONAL { ?w :p ?x } }", (2, 2)),
        ("{ ?y :p ?v OPTIONAL { ?w :p ?x FILTER(?x = :b) } }", (1, 1)),
        (
            "{ ?y :p ?v OPTIONAL { ?w :p ?x FILTER(?x = :none) } }",
            (2, 2),
        ),
        ("{ VALUES ?w { :none } OPTIONAL { ?w :p ?y } }", (2, 2)),
        // No value inside, so every row fits.
        ("{ BIND(STR(?y) AS ?x) }", (2, 2)),
        // A group with a new value each time works as before.
        ("{ BIND(UUID() AS ?id) FILTER(BOUND(?x)) }", (2, 2)),
        // Fewer matches would change more here, so the group works as before.
        (
            &format!(
                "OPTIONAL {{ ?y :p ?z {{ BIND(COALESCE(?none, :zz) AS ?y) }} \
                 BIND(1 AS ?hit) }} {absent}"
            ),
            (0, 0),
        ),
        ("MINUS { ?y :p ?z { ?y :p ?v FILTER(BOUND(?z)) } }", (0, 0)),
    ] {
        assert_eq!(changed(group), expected, "{group}");
    }
}

#[test]
fn an_optional_of_a_nested_group_keeps_the_initial_values() {
    let data = [("a", "b"), ("c", "d")]
        .map(|(from, to)| Quad::new(iri(from), iri("p"), iri(to), GraphName::DefaultGraph))
        .into_iter()
        .collect::<Dataset>();
    let changed = |group: &str, name: &str, value: &str| {
        let query = SparqlParser::new()
            .with_rdflib_query_context()
            .parse_query(&format!("PREFIX : <urn:> SELECT * {{ ?y :p ?x {group} }}"))
            .unwrap();
        let Query::Select { pattern, .. } = query else {
            panic!("expected a SELECT")
        };
        let insert = vec![QuadPattern {
            subject: Variable::new("y").unwrap().into(),
            predicate: iri("new").into(),
            object: iri("a").into(),
            graph_name: GraphNamePattern::DefaultGraph,
        }];
        QueryEvaluator::new()
            .with_initial_bindings([(Variable::new(name).unwrap(), Term::from(iri(value)))])
            .prepare_delete_insert(Vec::new(), insert, None, None, &pattern)
            .execute(&data)
            .unwrap()
            .map(Result::unwrap)
            .count()
    };
    // The rows of a subquery only have the variables that it returns.
    for before in ["?y :p ?k", "{ SELECT ?y { ?y :p ?k } }"] {
        for (optional, name, value, expected) in [
            // Nothing has this ?z, so the OPTIONAL gives no ?x and every row fits.
            ("?z :p ?x", "z", "none", 2),
            ("?z :p ?x", "z", "a", 1),
            ("?z :p ?x FILTER(?z = ?c)", "c", "none", 2),
            ("?z :p ?x FILTER(?z = ?c)", "c", "a", 1),
            ("?z :p ?x FILTER(!BOUND(?c))", "c", "a", 2),
        ] {
            let group = format!("{{ {before} OPTIONAL {{ {optional} }} }}");
            assert_eq!(
                changed(&group, name, value),
                expected,
                "{group} with ?{name} = :{value}"
            );
        }
    }
}
