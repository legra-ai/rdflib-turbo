//! The explicit 1.2 mode must execute the shared scheduler, not the AF loop.
use inference_engine::shacl12::Limits;
use pyshacl_turbo_engine::{
    InferenceRules,
    oxigraph::{io::RdfFormat, model::*},
    parse_graph,
};
use std::{num::NonZeroU64, sync::atomic::AtomicBool};

fn limits() -> Limits {
    Limits::new(
        10,
        NonZeroU64::new(10_000).unwrap(),
        NonZeroU64::new(100).unwrap(),
    )
}

#[test]
fn global_same_order_rules_see_one_frozen_phase_without_mutating_the_base() {
    let rules = parse_graph(r#"
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:p> a sh:SPARQLRule ; sh:construct "CONSTRUCT { <urn:s> <urn:p> true } WHERE { FILTER NOT EXISTS { <urn:s> <urn:q> true } }" .
        <urn:q> a sh:SPARQLRule ; sh:construct "CONSTRUCT { <urn:s> <urn:q> true } WHERE { FILTER NOT EXISTS { <urn:s> <urn:p> true } }" .
    "#, RdfFormat::Turtle, None).unwrap();
    let program = InferenceRules::compile(&rules, &[], 10).unwrap();
    let base = Dataset::new();
    let output =
        futures_lite::future::block_on(program.infer(&base, limits(), &AtomicBool::new(false)))
            .unwrap();
    assert_eq!(output.len().unwrap(), 2);
    assert_eq!(base.len(), 0);
}

#[test]
fn cancellation_and_limits_do_not_publish_partial_output() {
    let rules = parse_graph(
        r#"
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:r> a sh:SPARQLRule ; sh:construct "CONSTRUCT { <urn:s> <urn:p> [] } WHERE {}" .
    "#,
        RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let program = InferenceRules::compile(&rules, &[], 10).unwrap();
    let base = Dataset::new();
    assert!(
        futures_lite::future::block_on(program.infer(&base, limits(), &AtomicBool::new(false)))
            .is_err()
    );
    assert!(
        futures_lite::future::block_on(program.infer(&base, limits(), &AtomicBool::new(true)))
            .is_err()
    );
    assert_eq!(base.len(), 0);
}

#[test]
fn unsupported_required_semantics_fail_at_compilation() {
    for property in [
        "condition <urn:condition>",
        "expectedPredicate <urn:p>",
        "ruleProcessor <urn:processor>",
    ] {
        let rules = parse_graph(&format!(r#"
            @prefix sh: <http://www.w3.org/ns/shacl#> .
            <urn:r> a sh:SPARQLRule ; sh:{property} ; sh:construct "CONSTRUCT {{ <urn:s> <urn:p> true }} WHERE {{}}" .
        "#), RdfFormat::Turtle, None).unwrap();
        assert!(
            InferenceRules::compile(&rules, &[], 10).is_err(),
            "{property}"
        );
    }
}

#[test]
fn declared_custom_functions_cannot_silently_become_expression_errors() {
    let rules = parse_graph(r#"
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:function> a sh:SPARQLFunction ; sh:select "SELECT (true AS ?result) WHERE {}" .
        <urn:r> a sh:SPARQLRule ; sh:construct "CONSTRUCT { <urn:s> <urn:p> ?v } WHERE { BIND(<urn:function>() AS ?v) }" .
    "#, RdfFormat::Turtle, None).unwrap();
    assert!(InferenceRules::compile(&rules, &[], 10).is_err());
}

#[test]
fn original_w3c_same_order_matches_its_original_expected_rdf_list() {
    use sha2::{Digest, Sha256};
    let source = include_str!("fixtures/shacl12-inference/same-order.ttl");
    assert_eq!(
        Sha256::digest(source.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        "a17904e4d30a7f505c06d286ce4b896c53c98a2106c553d0073701d994c6b5bb"
    );
    let base_iri = "https://example.org/same-order";
    let graph = parse_graph(source, RdfFormat::Turtle, Some(base_iri)).unwrap();
    let program = InferenceRules::compile(
        &graph,
        &[("ex".into(), "http://example.com/ns#".into())],
        10,
    )
    .unwrap();
    let output =
        futures_lite::future::block_on(program.infer(&graph, limits(), &AtomicBool::new(false)))
            .unwrap();
    fn object(graph: &Dataset, subject: &Term, predicate: &str) -> Term {
        let subject = match subject {
            Term::NamedNode(n) => NamedOrBlankNodeRef::from(n.as_ref()),
            Term::BlankNode(n) => n.as_ref().into(),
            _ => panic!("RDF list subject"),
        };
        graph
            .quads_for_pattern(
                Some(subject),
                Some(NamedNodeRef::new(predicate).unwrap()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .next()
            .unwrap()
            .object
            .into_owned()
    }
    let rdf = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    let mut list = object(
        &graph,
        &NamedNode::new(base_iri).unwrap().into(),
        "http://www.w3.org/2001/sw/DataAccess/tests/test-manifest#result",
    );
    let mut count = 0;
    while list != Term::from(NamedNode::new(format!("{rdf}nil")).unwrap()) {
        let mut triple = object(&graph, &list, &format!("{rdf}first"));
        let s = object(&graph, &triple, &format!("{rdf}first"));
        triple = object(&graph, &triple, &format!("{rdf}rest"));
        let p = object(&graph, &triple, &format!("{rdf}first"));
        triple = object(&graph, &triple, &format!("{rdf}rest"));
        let o = object(&graph, &triple, &format!("{rdf}first"));
        let Term::NamedNode(s) = s else {
            panic!("original fixture subject")
        };
        let Term::NamedNode(p) = p else {
            panic!("original fixture predicate")
        };
        assert!(
            output
                .contains(&Quad::new(s, p, o, GraphName::DefaultGraph))
                .unwrap()
        );
        count += 1;
        list = object(&graph, &list, &format!("{rdf}rest"));
    }
    assert_eq!(output.len().unwrap(), count);
}

#[test]
fn layers_and_run_once_are_executed_by_the_shared_controller() {
    let graph = parse_graph(
        r#"
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:first> a sh:SPARQLRule ; sh:runOnce true ; sh:layer -0.5 ;
            sh:construct "CONSTRUCT { <urn:s> <urn:p> [] } WHERE {}" .
        <urn:second> a sh:SPARQLRule ; sh:layer 0.5 ;
            sh:construct "CONSTRUCT { <urn:s> <urn:q> ?v } WHERE { <urn:s> <urn:p> ?v }" .
    "#,
        RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let program = InferenceRules::compile(&graph, &[], 10).unwrap();
    let base = Dataset::new();
    let output =
        futures_lite::future::block_on(program.infer(&base, limits(), &AtomicBool::new(false)))
            .unwrap();
    assert_eq!(output.len().unwrap(), 2);
    let p = NamedNode::new("urn:p").unwrap();
    let q = NamedNode::new("urn:q").unwrap();
    let value = output
        .quads_for_pattern(None, Some(p.as_ref()), None, None)
        .next()
        .unwrap()
        .unwrap()
        .object;
    assert!(
        output
            .quads_for_pattern(None, Some(q.as_ref()), Some(value.as_ref()), None)
            .next()
            .unwrap()
            .is_ok()
    );
}

#[test]
fn query_reads_obey_work_budget_even_without_output() {
    let rules = parse_graph(r#"
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:r> a sh:SPARQLRule ; sh:construct "CONSTRUCT { ?s <urn:q> ?o } WHERE { ?s <urn:p> ?o FILTER(isLiteral(?o)) }" .
    "#, RdfFormat::Turtle, None).unwrap();
    let program = InferenceRules::compile(&rules, &[], 10).unwrap();
    let base = parse_graph("<urn:s> <urn:p> <urn:o> .", RdfFormat::Turtle, None).unwrap();
    assert!(
        futures_lite::future::block_on(program.infer(&base, limits(), &AtomicBool::new(false)))
            .unwrap()
            .is_empty()
            .unwrap()
    );
    let limits = Limits::new(
        10,
        NonZeroU64::new(3).unwrap(),
        NonZeroU64::new(100).unwrap(),
    );
    assert!(
        futures_lite::future::block_on(program.infer(&base, limits, &AtomicBool::new(false)))
            .is_err()
    );
    assert_eq!(base.len(), 1);
}

#[test]
fn named_graphs_and_literal_lexical_forms_are_preserved() {
    let rules = parse_graph(r#"
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:r> a sh:SPARQLRule ; sh:construct "CONSTRUCT { ?s <urn:q> ?o } WHERE { GRAPH <urn:g> { ?s <urn:p> ?o } }" .
    "#, RdfFormat::Turtle, None).unwrap();
    let program = InferenceRules::compile(&rules, &[], 10).unwrap();
    let base = pyshacl_turbo_engine::parse_dataset(
        r#"<urn:g> { <urn:s> <urn:p> "01"^^<http://www.w3.org/2001/XMLSchema#integer> }
        <urn:other> { <urn:s> <urn:p> "02"^^<http://www.w3.org/2001/XMLSchema#integer> }"#,
        RdfFormat::TriG,
        None,
    )
    .unwrap();
    let output =
        futures_lite::future::block_on(program.infer(&base, limits(), &AtomicBool::new(false)))
            .unwrap();
    assert_eq!(output.len().unwrap(), 1);
    let object = output.iter().next().unwrap().unwrap().object;
    assert_eq!(
        object,
        Term::Literal(Literal::new_typed_literal(
            "01",
            NamedNode::new("http://www.w3.org/2001/XMLSchema#integer").unwrap()
        ))
    );
    assert_eq!(base.len(), 2);
}
