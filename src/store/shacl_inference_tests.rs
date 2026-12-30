//! Validation sees inference without publishing base or derived private state.
use std::sync::{Arc, Mutex};

use oxigraph::model::*;
use oxigraph::store::Store;
use pyshacl_turbo_engine::{CompiledShapes, Options};
use turbo_rdf_io::RdfSyntax;

use super::*;
use crate::inference::InferenceRequest;
use crate::shacl::InferenceMode as Mode;
use crate::store::operations::{Operation, Reply};
use crate::store::session::{Control, Session};

fn node(local: &str) -> NamedNode {
    NamedNode::new(format!("urn:{local}")).unwrap()
}

fn shapes() -> Arc<CompiledShapes> {
    let graph = pyshacl_turbo_engine::IndexedShapesSource::parse_graph(
        "@prefix sh:<http://www.w3.org/ns/shacl#>. <urn:S> sh:targetSubjectsOf <urn:parent>; sh:class <urn:Required>.",
        RdfSyntax::Turtle, None,
    ).unwrap();
    Arc::new(CompiledShapes::compile(graph, false).unwrap())
}

fn request(mode: Mode) -> InferenceStage {
    InferenceStage {
        mode,
        request: InferenceRequest::default(),
    }
}

fn seed(transaction: &mut oxigraph::store::Transaction<'_>, graph: GraphName) {
    transaction.insert(&Quad::new(
        node("s"),
        node("child"),
        node("o"),
        graph.clone(),
    ));
    transaction.insert(&Quad::new(
        node("child"),
        NamedNode::new_unchecked("http://www.w3.org/2000/01/rdf-schema#subPropertyOf"),
        node("parent"),
        graph,
    ));
}

#[test]
fn inference_validation_private_delta_preserves_named_blank_and_default_scope() {
    for mode in [Mode::Rdfs, Mode::Owlrl, Mode::Both] {
        for graph in [
            GraphName::DefaultGraph,
            node("named").into(),
            BlankNode::new("selected").unwrap().into(),
        ] {
            let store = Store::new().unwrap();
            let mut transaction = store.start_transaction().unwrap();
            seed(&mut transaction, graph.clone());
            // Tempting membership outside the selected graph must stay invisible.
            transaction.insert(&Quad::new(
                node("s"),
                NamedNode::new_unchecked("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"),
                node("Required"),
                node("outside"),
            ));
            let (report, delta) = validate(
                &transaction,
                &shapes(),
                Options::default(),
                true,
                Some(graph.clone()),
                Preparation {
                    ontology: None,
                    inference: Some(request(mode)),
                },
            )
            .unwrap();
            assert!(!report.into_output().0);
            assert_eq!(transaction.len().unwrap(), 3);
            assert!(delta.inference.additions().next().is_some());
            assert!(
                delta
                    .inference
                    .additions()
                    .all(|quad| quad.graph_name.is_default_graph())
            );
            delta.apply(&mut transaction);
            assert!(
                transaction
                    .quads_for_pattern(
                        Some(node("s").as_ref().into()),
                        Some(node("parent").as_ref()),
                        Some(node("o").as_ref().into()),
                        Some(graph.as_ref())
                    )
                    .next()
                    .unwrap()
                    .is_ok()
            );
        }
    }
}

#[test]
fn readonly_inference_uses_committed_snapshot_without_reserving_active_writer() {
    let store = Store::new().unwrap();
    let mut transaction = store.start_transaction().unwrap();
    seed(&mut transaction, GraphName::DefaultGraph);
    transaction.commit().unwrap();
    let control = Arc::new(Mutex::new(Control::new(store.clone())));
    let writer = Session::start(control.clone()).unwrap();
    let source = crate::store::NativeStore { control };
    let report = source
        .validate_readonly(
            &shapes(),
            Options::default(),
            None,
            None,
            Some(request(Mode::Rdfs)),
        )
        .unwrap();
    assert!(!report.into_output().0);
    assert_eq!(store.len().unwrap(), 2);
    writer.finish(false).unwrap();
}

#[test]
fn pending_transaction_inference_accepts_only_derived_output_and_cas_failure_rolls_back() {
    for changed in [false, true] {
        let store = Store::new().unwrap();
        let control = Arc::new(Mutex::new(Control::new(store.clone())));
        let session = Session::start(control).unwrap();
        session.execute(Operation::Update("INSERT DATA {<urn:s> <urn:child> <urn:o>. <urn:child> <http://www.w3.org/2000/01/rdf-schema#subPropertyOf> <urn:parent>}".into(), None, Default::default())).unwrap();
        let Reply::PreparedValidation(output) = session
            .execute(Operation::ValidateInferred {
                shapes: shapes(),
                options: Options::default(),
                inplace: true,
                graph: None,
                ontology: None,
                inference: Box::new(request(Mode::Rdfs)),
            })
            .unwrap()
        else {
            panic!("prepared validation")
        };
        let (report, revision) = *output;
        assert!(!report.into_output().0);
        assert!(matches!(
            session.execute(Operation::Len).unwrap(),
            Reply::Count(2)
        ));
        assert_eq!(store.len().unwrap(), 0);
        if changed {
            session
                .execute(Operation::Update(
                    "INSERT DATA {<urn:mutation> <urn:p> <urn:o>}".into(),
                    None,
                    Default::default(),
                ))
                .unwrap();
            assert!(session.accept_validation(revision).is_err());
            assert_eq!(store.len().unwrap(), 0);
        } else {
            session.accept_validation(revision).unwrap();
            session.finish(true).unwrap();
            assert!(
                store
                    .quads_for_pattern(
                        Some(node("s").as_ref().into()),
                        Some(node("parent").as_ref()),
                        Some(node("o").as_ref().into()),
                        Some(node("pyshacl:inference").as_ref().into())
                    )
                    .next()
                    .unwrap()
                    .is_ok()
            );
        }
    }
}

#[test]
fn publication_keeps_full_inference_roles_and_exact_override_graph_kinds() {
    use std::collections::HashSet;
    for override_graph in [
        None,
        Some(GraphName::DefaultGraph),
        Some(NamedNode::new_unchecked("urn:scope").into()),
        Some(BlankNode::new_unchecked("urn:scope").into()),
    ] {
        let rule = Quad::new(
            node("s"),
            node("p"),
            node("o"),
            NamedNode::new_unchecked("urn:logical"),
        );
        let inferred = GeneralizedQuad::new(
            Literal::new_simple_literal("subject"),
            Literal::new_simple_literal("predicate"),
            node("value"),
            BlankNode::new_unchecked("urn:logical"),
        );
        let delta = ValidationDelta {
            data: Dataset::from_iter([rule.clone()]),
            inoculation: Default::default(),
            inference: crate::inference::InferenceDelta::from_additions(
                GeneralizedDataset::from_iter([inferred.clone()]),
            ),
            graph: override_graph.clone(),
        };
        let store = Store::new().unwrap();
        let mut transaction = store.start_transaction().unwrap();
        delta.apply(&mut transaction);
        let mut wanted_rule = GeneralizedQuad::from(rule);
        let mut wanted_inferred = inferred;
        if let Some(graph) = override_graph {
            wanted_rule.graph_name = graph.clone();
            wanted_inferred.graph_name = graph;
        }
        let wanted = HashSet::from([wanted_rule, wanted_inferred]);
        let actual = transaction
            .generalized_quads_for_pattern(None, None, None, None)
            .collect::<std::result::Result<HashSet<_>, _>>()
            .unwrap();
        assert_eq!(actual, wanted);
        transaction.commit().unwrap();
        let committed = store
            .generalized_quads_for_pattern(None, None, None, None)
            .collect::<std::result::Result<HashSet<_>, _>>()
            .unwrap();
        assert_eq!(committed, wanted);
    }
}

fn subclass_ontology() -> Dataset {
    pyshacl_turbo_engine::parse_graph(
        "<urn:child> <http://www.w3.org/2000/01/rdf-schema#subPropertyOf> <urn:parent> .",
        RdfSyntax::NTriples,
        None,
    )
    .unwrap()
}

#[test]
fn inoculation_feeds_inference_and_publishes_only_when_in_place() {
    let axiom = |graph: GraphNameRef<'_>| {
        Quad::new(
            node("child"),
            NamedNode::new_unchecked("http://www.w3.org/2000/01/rdf-schema#subPropertyOf"),
            node("parent"),
            graph.into_owned(),
        )
    };
    for inference in [None, Some(Mode::Rdfs)] {
        for (graph, destination) in [
            (None, GraphName::from(node("pyshacl:inoculation"))),
            (Some(GraphName::from(node("named"))), node("named").into()),
        ] {
            for inplace in [false, true] {
                let store = Store::new().unwrap();
                let mut transaction = store.start_transaction().unwrap();
                let data = graph.clone().unwrap_or(GraphName::DefaultGraph);
                transaction.insert(&Quad::new(node("s"), node("child"), node("o"), data));
                let ontology = subclass_ontology();
                let (report, delta) = validate(
                    &transaction,
                    &shapes(),
                    Options::default(),
                    inplace,
                    graph.clone(),
                    Preparation {
                        ontology: Some(&ontology),
                        inference: inference.map(request),
                    },
                )
                .unwrap();
                // Only inference over the inoculated axiom derives a <urn:parent> focus.
                assert_eq!(report.into_output().0, inference.is_none());
                assert_eq!(transaction.len().unwrap(), 1);
                assert_eq!(delta.inoculation.additions().count(), usize::from(inplace));
                delta.apply(&mut transaction);
                assert_eq!(
                    transaction.contains(&axiom(destination.as_ref())).unwrap(),
                    inplace
                );
                assert_eq!(
                    transaction.len().unwrap() > 2,
                    inplace && inference.is_some()
                );
            }
        }
    }
}

#[test]
fn readonly_inoculation_validates_the_committed_snapshot_unchanged() {
    let store = Store::new().unwrap();
    let mut transaction = store.start_transaction().unwrap();
    transaction.insert(&Quad::new(
        node("s"),
        node("child"),
        node("o"),
        GraphName::DefaultGraph,
    ));
    transaction.commit().unwrap();
    let control = Arc::new(Mutex::new(Control::new(store.clone())));
    let source = crate::store::NativeStore { control };
    let ontology = subclass_ontology();
    for inference in [None, Some(Mode::Rdfs)] {
        let report = source
            .validate_readonly(
                &shapes(),
                Options::default(),
                None,
                Some(&ontology),
                inference.map(request),
            )
            .unwrap();
        // Only inference over the inoculated axiom produces a <urn:parent> focus.
        assert_eq!(report.into_output().0, inference.is_none());
    }
    assert_eq!(store.len().unwrap(), 1);
}

#[test]
fn rule_expansion_reads_inoculated_and_inferred_overlays_and_keeps_every_delta() {
    let graph_source = pyshacl_turbo_engine::IndexedShapesSource::parse_graph(
        "@prefix sh:<http://www.w3.org/ns/shacl#>. <urn:R> sh:targetSubjectsOf <urn:parent>; sh:rule [a sh:TripleRule; sh:subject sh:this; sh:predicate <urn:derived>; sh:object <urn:value>].",
        RdfSyntax::Turtle,
        None,
    )
    .unwrap();
    let rules = CompiledShapes::compile(graph_source, true).unwrap();
    let count = |transaction: &oxigraph::store::Transaction<'_>, predicate: &str| {
        transaction
            .quads_for_pattern(None, Some(node(predicate).as_ref()), None, None)
            .count()
    };
    for inference in [None, Some(Mode::Rdfs)] {
        for graph in [None, Some(GraphName::from(node("named")))] {
            let store = Store::new().unwrap();
            let mut transaction = store.start_transaction().unwrap();
            let data = graph.clone().unwrap_or(GraphName::DefaultGraph);
            transaction.insert(&Quad::new(node("s"), node("child"), node("o"), data));
            let ontology = subclass_ontology();
            let (output, delta) = expand(
                &transaction,
                &rules,
                Options::default(),
                graph.clone(),
                Preparation {
                    ontology: Some(&ontology),
                    inference: inference.map(request),
                },
            )
            .unwrap();
            assert!(output.warnings.is_empty() && !output.diagnostics);
            // Nothing is published before acceptance.
            assert_eq!(transaction.len().unwrap(), 1);
            delta.apply(&mut transaction);
            // The rule targets <urn:parent> subjects: only inference over the
            // inoculated axiom produces one.
            assert_eq!(
                count(&transaction, "parent"),
                usize::from(inference.is_some())
            );
            assert_eq!(
                count(&transaction, "derived"),
                usize::from(inference.is_some())
            );
            let axiom = transaction
                .quads_for_pattern(
                    Some(node("child").as_ref().into()),
                    None,
                    Some(node("parent").as_ref().into()),
                    None,
                )
                .count();
            assert_eq!(axiom, 1);
        }
    }
}
