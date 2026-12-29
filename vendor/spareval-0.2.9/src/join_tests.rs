//! Joins in the order of RDFLib, where the right side starts with the values of the left row.
use crate::{QueryEvaluationError, QueryEvaluator, QueryResults, QuerySolutionIter};
use oxrdf::{Dataset, GraphName, NamedNode, Quad, Term, Variable};
use spargebra::SparqlParser;
use spargebra::algebra::GraphPattern;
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
}

#[test]
fn an_error_of_the_nested_group_is_not_dropped() {
    let error = rows(
        "GRAPH ?g { ?s :p ?o } { BIND(:zz AS ?g) SERVICE :x { ?a ?b ?c } }",
        &[],
    );
    assert!(error.is_err());
}
