//! Original-RDFLib query contexts preserve native ownership and algebra scopes.

use oxigraph::model::{GraphName, Literal, Quad, Term, Variable};
use oxigraph::sparql::{QueryResults, SparqlEvaluator};
use oxigraph::store::Store;

use super::exact_terms::node;

#[test]
fn rdflib_exists_optional_does_not_retry_an_unanalyzed_left_scope() {
    let store = Store::new().unwrap();
    store
        .insert(
            Quad::new(
                node("a"),
                node("p"),
                Literal::from("A"),
                GraphName::DefaultGraph,
            )
            .as_ref(),
        )
        .unwrap();
    store
        .insert(
            Quad::new(
                node("b"),
                node("p"),
                Literal::from("B"),
                GraphName::DefaultGraph,
            )
            .as_ref(),
        )
        .unwrap();
    let QueryResults::Boolean(actual) = SparqlEvaluator::new()
        .with_rdflib_query_context()
        .parse_query("ASK { VALUES ?s { <urn:a> } FILTER EXISTS { BIND(1 AS ?x) OPTIONAL { ?s <urn:p> \"B\" } } }")
        .unwrap()
        .with_initial_bindings([(Variable::new("unused").unwrap(), node("a").into())])
        .on_store(&store).execute().unwrap()
    else { panic!("Expected ASK") };
    assert!(actual);
}

#[test]
fn rdflib_initial_bindings_cross_projections_and_allow_bind_replacement() {
    let store = Store::new().unwrap();
    store
        .insert(
            Quad::new(
                node("a"),
                node("p"),
                Literal::from("A"),
                GraphName::DefaultGraph,
            )
            .as_ref(),
        )
        .unwrap();
    store
        .insert(
            Quad::new(
                node("b"),
                node("p"),
                Literal::from("B"),
                GraphName::DefaultGraph,
            )
            .as_ref(),
        )
        .unwrap();
    // bounded: reference-derived projection and correlated merge contracts.
    for (query, expected) in [
        (
            "SELECT ?o WHERE { ?s <urn:p> ?o }",
            vec![Literal::from("A").into()],
        ),
        (
            "SELECT ?o WHERE { { SELECT ?o WHERE { ?s <urn:p> ?o } } }",
            vec![Literal::from("A").into()],
        ),
        ("SELECT (?s AS ?alias) WHERE {}", vec![node("a").into()]),
        ("SELECT ?s WHERE { VALUES ?s { <urn:b> } }", vec![]),
        (
            "SELECT ?o WHERE { VALUES ?s {<urn:a>} {SELECT ?o WHERE {VALUES ?o {1 1}} LIMIT 2}}",
            vec![Literal::from(1).into(), Literal::from(1).into()],
        ),
        (
            "SELECT ?o WHERE { BIND(<urn:b> AS ?s) { SELECT DISTINCT ?o WHERE { ?s <urn:p> ?o } } }",
            vec![],
        ),
        (
            "SELECT ?s WHERE { BIND(<urn:b> AS ?s) }",
            vec![node("b").into()],
        ),
        (
            "SELECT ?s WHERE { { SELECT ?s WHERE { BIND(<urn:b> AS ?s) } } }",
            vec![node("b").into()],
        ),
        (
            "SELECT ?s WHERE { VALUES ?s { <urn:a> } { SELECT ?s WHERE { BIND(<urn:b> AS ?s) } } }",
            vec![node("a").into()],
        ),
        (
            "SELECT ?s WHERE { BIND(<urn:a> AS ?s) { SELECT ?s WHERE { BIND(<urn:b> AS ?s) } } }",
            vec![node("a").into()],
        ),
        (
            "SELECT ?s WHERE { VALUES ?s { <urn:a> } { SELECT ?s WHERE { VALUES ?s { <urn:b> } } } }",
            vec![],
        ),
    ] {
        let QueryResults::Solutions(solutions) = SparqlEvaluator::new()
            .parse_query(query)
            .unwrap()
            .with_initial_bindings([(Variable::new("s").unwrap(), node("a").into())])
            .on_store(&store)
            .execute()
            .unwrap()
        else {
            panic!("Expected SELECT")
        };
        assert_eq!(solutions.variables().len(), 1, "{query}");
        let values = solutions
            .map(|row| row.unwrap().get(0).unwrap().clone())
            .collect::<Vec<Term>>();
        assert_eq!(values, expected, "{query}");
    }
}

#[test]
fn rdflib_initial_bindings_do_not_expand_strict_substitution_scope() {
    let store = Store::new().unwrap();
    let result = SparqlEvaluator::new()
        .parse_query("SELECT ?o WHERE { ?s <urn:p> ?o }")
        .unwrap()
        .with_initial_bindings([(Variable::new("unused").unwrap(), node("a").into())])
        .substitute_variable(Variable::new("s").unwrap(), node("a"))
        .on_store(&store)
        .execute();
    assert!(
        result.is_err(),
        "strict substitutions cannot bind hidden variables"
    );
}

#[test]
fn a_group_that_binds_another_value_does_not_join() {
    let store = Store::new().unwrap();
    let QueryResults::Solutions(mut solutions) = SparqlEvaluator::new()
        .parse_query(
            "SELECT ?s WHERE { VALUES ?s { <urn:a> } { SELECT ?s WHERE { BIND(<urn:b> AS ?s) } } }",
        )
        .unwrap()
        .with_initial_bindings([])
        .on_store(&store)
        .execute()
        .unwrap()
    else {
        panic!("Expected SELECT")
    };
    assert!(solutions.next().is_none());
}

#[test]
fn rdflib_exists_preserves_independent_group_wrappers() {
    let store = Store::new().unwrap();
    // bounded: three original-RDFLib EXISTS shapes and two parameter contexts.
    for binding in ["unused", "s"] {
        for (body, expected) in [
            ("BIND(<urn:b> AS ?s)", true),
            ("{ BIND(<urn:b> AS ?s) }", false),
            ("{ SELECT ?s WHERE { BIND(<urn:b> AS ?s) } }", false),
        ] {
            let query = format!("ASK {{ VALUES ?s {{ <urn:a> }} FILTER EXISTS {{ {body} }} }}");
            let QueryResults::Boolean(actual) = SparqlEvaluator::new()
                .with_rdflib_query_context()
                .parse_query(&query)
                .unwrap()
                .with_initial_bindings([(Variable::new(binding).unwrap(), node("a").into())])
                .on_store(&store)
                .execute()
                .unwrap()
            else {
                panic!("Expected ASK")
            };
            assert_eq!(actual, expected, "{binding}: {body}");
        }
    }
}

#[test]
fn rdflib_context_keeps_join_barriers_optional_scope_and_minus_domains() {
    let store = Store::new().unwrap();
    store
        .insert(
            Quad::new(
                node("a"),
                node("p"),
                Literal::from("A"),
                GraphName::DefaultGraph,
            )
            .as_ref(),
        )
        .unwrap();
    store
        .insert(
            Quad::new(
                node("b"),
                node("p"),
                Literal::from("B"),
                GraphName::DefaultGraph,
            )
            .as_ref(),
        )
        .unwrap();
    // bounded: reference-derived algebra cases, each with at most two rows.
    for (query, expected) in [
        (
            "SELECT ?s WHERE { VALUES ?s { <urn:a> } { SELECT DISTINCT ?s WHERE { BIND(<urn:b> AS ?s) } } }",
            vec![],
        ),
        (
            "SELECT ?s WHERE { VALUES ?s { <urn:a> } { SELECT ?s WHERE { BIND(<urn:b> AS ?s) } LIMIT 1 } }",
            vec![],
        ),
        (
            "SELECT ?o WHERE { VALUES ?s { <urn:a> } OPTIONAL { { SELECT ?o WHERE { ?s <urn:p> ?o } } } }",
            // The subquery does not return ?s, so it is another variable.
            vec![Literal::from("A").into(), Literal::from("B").into()],
        ),
        (
            "SELECT ?x WHERE { VALUES ?x {1} MINUS { VALUES ?y {2} } }",
            vec![],
        ),
        (
            "SELECT ?s WHERE { VALUES ?s { <urn:a> } MINUS { { SELECT ?x WHERE { BIND(1 AS ?x) } } } }",
            vec![node("a").into()],
        ),
    ] {
        let QueryResults::Solutions(solutions) = SparqlEvaluator::new()
            .parse_query(query)
            .unwrap()
            .with_initial_bindings([(Variable::new("unused").unwrap(), node("a").into())])
            .on_store(&store)
            .execute()
            .unwrap()
        else {
            panic!("Expected SELECT")
        };
        let mut values = solutions
            .map(|row| row.unwrap().get(0).unwrap().clone())
            .collect::<Vec<Term>>();
        values.sort_by_key(ToString::to_string);
        assert_eq!(values, expected, "{query}");
    }
}
