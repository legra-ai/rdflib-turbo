//! Repeated body matches must not multiply a fixed property-typing head.
use oxigraph::model::{GraphName, Literal, NamedNode, Quad};
use oxigraph::store::Store;
use rdf_reasoning::RuleId;

use super::CompiledRule;

#[test]
fn projection_reuse_canonicalizes_unbound_suffixes_before_distinct() {
    use oxigraph::model::Term;
    use oxigraph::sparql::{QueryResults, SparqlEvaluator};

    let store = Store::new().unwrap();
    let QueryResults::Solutions(rows) = SparqlEvaluator::new()
        .parse_query(
            "SELECT DISTINCT ?x ?y WHERE { \
             VALUES (?x ?y ?z) { (1 UNDEF 9) (1 UNDEF UNDEF) (2 2 9) } \
             FILTER(?z = 9 || !BOUND(?z)) }",
        )
        .unwrap()
        .on_store(&store)
        .execute()
        .unwrap()
    else {
        panic!("expected SELECT solutions");
    };
    let value = |term: Option<&Term>| match term {
        None => None,
        Some(Term::Literal(literal)) => Some(literal.value().to_owned()),
        Some(_) => panic!("expected the numeric VALUES term"),
    };
    let mut actual = rows
        .map(|row| {
            let row = row.unwrap();
            (value(row.get("x")), value(row.get("y")))
        })
        .collect::<Vec<_>>();
    actual.sort();
    assert_eq!(
        actual,
        vec![
            (Some("1".to_owned()), None),
            (Some("2".to_owned()), Some("2".to_owned())),
        ],
        "private body bindings must not distinguish equal projected mappings"
    );
}

#[test]
fn projection_reuse_preserves_bags_variable_order_and_outer_bindings() {
    use oxigraph::sparql::{QueryResults, SparqlEvaluator};

    let store = Store::new().unwrap();
    for index in 0..2 {
        store
            .insert(&Quad::new(
                NamedNode::new(format!("urn:projection:s{index}")).unwrap(),
                NamedNode::new("urn:projection:p").unwrap(),
                Literal::new_simple_literal(format!("value {index}")),
                GraphName::DefaultGraph,
            ))
            .unwrap();
    }
    for (query, columns, expected) in [
        (
            "SELECT ?p WHERE { ?s ?p ?o }",
            vec!["p"],
            vec![vec!["<urn:projection:p>"], vec!["<urn:projection:p>"]],
        ),
        (
            "SELECT ?o ?s WHERE { ?s ?p ?o }",
            vec!["o", "s"],
            vec![
                vec!["\"value 0\"", "<urn:projection:s0>"],
                vec!["\"value 1\"", "<urn:projection:s1>"],
            ],
        ),
        (
            "SELECT ?s ?label WHERE { VALUES ?label { \"outer\" } { SELECT ?s WHERE { ?s ?p ?o } } }",
            vec!["s", "label"],
            vec![
                vec!["<urn:projection:s0>", "\"outer\""],
                vec!["<urn:projection:s1>", "\"outer\""],
            ],
        ),
        (
            "SELECT ?s WHERE { VALUES ?s { <urn:projection:s0> } { SELECT ?s WHERE { ?s ?p ?o } } }",
            vec!["s"],
            vec![vec!["<urn:projection:s0>"]],
        ),
    ] {
        let QueryResults::Solutions(rows) = SparqlEvaluator::new()
            .parse_query(query)
            .unwrap()
            .on_store(&store)
            .execute()
            .unwrap()
        else {
            panic!("expected SELECT solutions");
        };
        let mut actual = rows
            .map(|row| {
                let row = row.unwrap();
                columns
                    .iter()
                    .map(|column| row.get(*column).unwrap().to_string())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        actual.sort();
        assert_eq!(actual, expected, "{query}");
    }
}

#[test]
fn rdf1_projection_preserves_one_exact_property_head() {
    let store = Store::new().unwrap();
    for index in 0..128 {
        store
            .insert(&Quad::new(
                NamedNode::new(format!("urn:projection:s{index}")).unwrap(),
                NamedNode::new("urn:projection:p").unwrap(),
                Literal::new_simple_literal(format!("value {index}")),
                GraphName::DefaultGraph,
            ))
            .unwrap();
    }
    let heads = CompiledRule::from_catalogue(RuleId::Rdf1)
        .unwrap()
        .into_query()
        .on_store(&store)
        .execute_inference_construct()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        heads.len(),
        1,
        "rdf1 must project the distinct property once"
    );
    assert_eq!(heads[0].subject.to_string(), "<urn:projection:p>");
    assert_eq!(
        heads[0].predicate.to_string(),
        "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>"
    );
    assert_eq!(
        heads[0].object.to_string(),
        "<http://www.w3.org/1999/02/22-rdf-syntax-ns#Property>"
    );
}

#[cfg(feature = "allocation-profiling")]
#[test]
#[ignore = "isolated native query allocation regression, run explicitly with one test thread"]
fn rdf1_projection_does_not_allocate_a_second_tuple_per_assertion() {
    use crate::allocation_tests::measure_requested;

    let store = Store::new().unwrap();
    for index in 0..4096 {
        store
            .insert(&Quad::new(
                NamedNode::new(format!("urn:projection:s{index}")).unwrap(),
                NamedNode::new("urn:projection:p").unwrap(),
                Literal::new_simple_literal(format!("value {index}")),
                GraphName::DefaultGraph,
            ))
            .unwrap();
    }
    let query = CompiledRule::from_catalogue(RuleId::Rdf1)
        .unwrap()
        .into_query();
    let (heads, observed) = measure_requested(|| {
        query
            .on_store(&store)
            .execute_leased_inference_construct()
            .unwrap()
            .map(|head| std::hint::black_box(head.unwrap()))
            .count()
    });
    assert_eq!(heads, 1);
    println!("RDF1_SOURCE_ALLOCATION {observed:?}");
    // One input tuple per assertion, plus a fixed allowance for preparing this
    // single-pattern query and its one distinct head. Projection must reuse
    // each owned input tuple instead of allocating another one per row.
    assert!(
        observed.calls <= 4096 + 256,
        "projection allocated another tuple for each assertion: {observed:?}"
    );
}
