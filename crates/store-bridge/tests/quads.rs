use iri_rfc3987::Iri;
use oxrdf::{BlankNode, GeneralizedQuad, GraphName, Literal, NamedNode};
use rdf_structural_model::{
    GeneralizedGraphName, GeneralizedTerm, GeneralizedTriple, GraphName as ModelGraph, TermView,
};
use turbo_store_bridge::{BridgeError, Limits, TermBridge};

fn bridge(bytes: usize) -> TermBridge<'static> {
    TermBridge::new(
        Iri::parse("urn:scope").unwrap(),
        Limits::new(32, bytes).unwrap(),
    )
}

#[test]
fn generalized_positions_and_all_graph_kinds_round_trip() {
    let bridge = bridge(4096);
    for graph in [
        GraphName::DefaultGraph,
        NamedNode::new("urn:graph").unwrap().into(),
        BlankNode::new("graph").unwrap().into(),
    ] {
        let native = GeneralizedQuad::new(
            Literal::new_simple_literal("subject"),
            BlankNode::new("predicate").unwrap(),
            Literal::new_typed_literal("003", oxrdf::vocab::xsd::INTEGER),
            graph,
        );
        let model = bridge.quad_to_model(native.as_ref()).unwrap();
        assert_eq!(bridge.quad_to_native(&model).unwrap(), native);
        let info = allocation_counter::measure(|| {
            let view = bridge.quad_view(native.as_ref()).unwrap();
            assert!(matches!(view.subject, TermView::Extension(_)));
            assert!(matches!(view.predicate, TermView::BlankNode(_)));
            assert!(matches!(view.object, TermView::Literal(_)));
            match (&native.graph_name, view.graph) {
                (GraphName::DefaultGraph, ModelGraph::Default) => {}
                (GraphName::NamedNode(iri), ModelGraph::Iri(model)) => {
                    assert_eq!(iri.as_str().as_ptr(), model.as_str().as_ptr())
                }
                (GraphName::BlankNode(blank), ModelGraph::BlankNode(model)) => {
                    assert_eq!(blank.as_str().as_ptr(), model.label().as_ptr())
                }
                _ => panic!("graph category changed"),
            }
        });
        assert_eq!(info.count_total, 0);
    }
}

#[test]
fn quad_budget_is_shared_across_positions_and_graph() {
    let native = GeneralizedQuad::new(
        Literal::new_simple_literal("123"),
        Literal::new_simple_literal("456"),
        Literal::new_simple_literal("789"),
        GraphName::DefaultGraph,
    );
    let limited = bridge(8);
    assert!(matches!(
        limited.quad_to_model(native.as_ref()),
        Err(BridgeError::OwnedBytesExceeded)
    ));
    let model = bridge(4096).quad_to_model(native.as_ref()).unwrap();
    assert!(matches!(
        limited.quad_to_native(&model),
        Err(BridgeError::OwnedBytesExceeded)
    ));
}

#[test]
fn unsupported_generalized_graph_never_becomes_default() {
    let term = || GeneralizedTerm::Literal(rdf_structural_model::Literal::string("literal"));
    let quad = rdf_structural_model::GeneralizedQuad::new(
        GeneralizedTriple::new(term(), term(), term()),
        GeneralizedGraphName::Term(term()),
    );
    assert!(matches!(
        bridge(4096).quad_to_native(&quad),
        Err(BridgeError::UnsupportedGraphName)
    ));
}
