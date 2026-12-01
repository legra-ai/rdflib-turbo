#![cfg(feature = "rdf-12")]

use iri_rfc3987::Iri;
use oxrdf::{BaseDirection, Literal, NamedNode, Term, Triple};
use proptest::prelude::*;
use rdf_structural_model::{GeneralizedTerm, GeneralizedTriple, TermView};
use turbo_store_bridge::{BridgeError, Limits, TermBridge};

fn bridge(depth: usize) -> TermBridge<'static> {
    TermBridge::new(
        Iri::parse("urn:test:scope").unwrap(),
        Limits::new(depth, 65536).unwrap(),
    )
}

fn nested(mut term: Term, depth: usize) -> Term {
    for _ in 0..depth {
        term = Term::Triple(Box::new(Triple::new(
            NamedNode::new("urn:s").unwrap(),
            NamedNode::new("urn:p").unwrap(),
            term,
        )));
    }
    term
}

#[test]
fn nested_borrowed_walk_allocates_nothing_and_preserves_original_text() {
    let bridge = bridge(32);
    let term = nested(Literal::new_simple_literal("leaf").into(), 32);
    let mut native = &term;
    for _ in 0..32 {
        let Term::Triple(triple) = native else {
            panic!("nested triple")
        };
        native = &triple.object;
    }
    let Term::Literal(leaf) = native else {
        panic!("leaf")
    };
    let info = allocation_counter::measure(|| {
        let mut view = bridge.view(term.as_ref()).unwrap();
        for _ in 0..32 {
            let TermView::Triple(triple) = view else {
                panic!("triple view")
            };
            assert!(matches!(triple.subject().unwrap(), TermView::Iri(_)));
            assert!(matches!(triple.predicate().unwrap(), TermView::Iri(_)));
            view = triple.object().unwrap();
        }
        let TermView::Extension(turbo_store_bridge::ExactExtension::SimpleString(text)) = view
        else {
            panic!("simple string")
        };
        assert_eq!(text.as_ptr(), leaf.value().as_ptr());
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn depth_is_checked_on_owned_conversion_and_lazy_traversal() {
    let term = nested(Literal::new_simple_literal("leaf").into(), 3);
    let limited = bridge(2);
    assert!(matches!(
        limited.to_model(term.as_ref()),
        Err(BridgeError::DepthExceeded)
    ));
    let TermView::Triple(first) = limited.view(term.as_ref()).unwrap() else {
        panic!("first")
    };
    let TermView::Triple(second) = first.object().unwrap() else {
        panic!("second")
    };
    assert!(matches!(second.object(), Err(BridgeError::DepthExceeded)));
    let model = bridge(3).to_model(term.as_ref()).unwrap();
    assert!(matches!(
        limited.to_native(&model),
        Err(BridgeError::DepthExceeded)
    ));
    assert_eq!(bridge(3).to_native(&model).unwrap(), term);
}

#[test]
fn directional_language_spelling_and_direction_round_trip() {
    let bridge = bridge(1);
    for direction in [BaseDirection::Ltr, BaseDirection::Rtl] {
        let term = Term::Literal(Literal::new_directional_language_tagged_literal_unchecked(
            "مرحبا",
            "aR",
            direction,
        ));
        let info = allocation_counter::measure(|| {
            bridge.view(term.as_ref()).unwrap();
        });
        assert_eq!(info.count_total, 0);
        assert_eq!(
            bridge
                .to_native(&bridge.to_model(term.as_ref()).unwrap())
                .unwrap(),
            term
        );
    }
}

#[test]
fn generalized_nested_positions_are_rejected_without_narrowing() {
    let bridge = bridge(2);
    let iri = || GeneralizedTerm::Iri(Iri::parse("urn:p").unwrap().into());
    let lit = || GeneralizedTerm::Literal(rdf_structural_model::Literal::string("x"));
    for triple in [
        GeneralizedTriple::new(lit(), iri(), iri()),
        GeneralizedTriple::new(iri(), lit(), iri()),
    ] {
        assert!(matches!(
            bridge.to_native(&GeneralizedTerm::Triple(Box::new(triple))),
            Err(BridgeError::UnsupportedNestedPosition)
        ));
    }
}

proptest! {
    #[test]
    fn recursive_exact_round_trips(depth in 0usize..16, value in ".{0,80}", typed in any::<bool>()) {
        let literal = if typed { Literal::new_typed_literal(value, oxrdf::vocab::xsd::STRING) }
            else { Literal::new_simple_literal(value) };
        let term = nested(literal.into(), depth);
        let bridge = bridge(16);
        let model = bridge.to_model(term.as_ref()).unwrap();
        prop_assert_eq!(bridge.to_native(&model).unwrap(), term);
    }
}
