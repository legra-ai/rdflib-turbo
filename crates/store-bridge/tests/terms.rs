use iri_rfc3987::Iri;
use oxrdf::{BlankNode, Literal, NamedNode, Term};
use proptest::prelude::*;
use rdf_structural_model::{BlankNodeId, GeneralizedTerm, TermView};
use turbo_store_bridge::{BridgeError, Limits, TermBridge};

fn bridge() -> TermBridge<'static> {
    TermBridge::new(
        Iri::parse("urn:dataset:a").unwrap(),
        Limits::new(32, 4096).unwrap(),
    )
}

#[test]
fn exact_atomic_round_trips() {
    let bridge = bridge();
    let terms: [Term; 7] = [
        NamedNode::new("urn:test:é").unwrap().into(),
        BlankNode::new("b1").unwrap().into(),
        Literal::new_simple_literal("3").into(),
        Literal::new_typed_literal("3", oxrdf::vocab::xsd::STRING).into(),
        Literal::new_typed_literal("001", oxrdf::vocab::xsd::INTEGER).into(),
        Literal::new_typed_literal("not an integer", oxrdf::vocab::xsd::INTEGER).into(),
        Literal::new_language_tagged_literal_unchecked("hello", "eN-gB").into(),
    ];
    for term in &terms {
        let model = bridge.to_model(term.as_ref()).unwrap();
        assert_eq!(&bridge.to_native(&model).unwrap(), term);
    }
    assert_ne!(
        bridge.to_model(terms[2].as_ref()).unwrap(),
        bridge.to_model(terms[3].as_ref()).unwrap()
    );
}

#[test]
fn borrowed_projection_retains_pointers_without_allocating() {
    let bridge = bridge();
    let term = Term::Literal(Literal::new_typed_literal(
        "000123",
        oxrdf::vocab::xsd::INTEGER,
    ));
    let native = match &term {
        Term::Literal(lit) => lit,
        _ => unreachable!(),
    };
    let info = allocation_counter::measure(|| {
        let TermView::Literal(literal) = bridge.view(term.as_ref()).unwrap() else {
            panic!("typed literal")
        };
        assert_eq!(literal.lexical().as_ptr(), native.value().as_ptr());
        assert_eq!(
            literal.metadata().datatype().as_str().as_ptr(),
            native.datatype().as_str().as_ptr()
        );
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn blank_scope_never_collapses() {
    let bridge = bridge();
    let term = Term::BlankNode(BlankNode::new("same").unwrap());
    let other = TermBridge::new(
        Iri::parse("urn:dataset:b").unwrap(),
        Limits::new(32, 4096).unwrap(),
    );
    let a = bridge.to_model(term.as_ref()).unwrap();
    let b = other.to_model(term.as_ref()).unwrap();
    assert_ne!(a, b);
    assert!(matches!(
        bridge.to_native(&b),
        Err(BridgeError::ForeignBlankScope)
    ));
    let invalid = GeneralizedTerm::BlankNode(
        BlankNodeId::try_new(
            Iri::parse("urn:dataset:a").unwrap().into(),
            "not a syntax label".to_owned(),
        )
        .unwrap(),
    );
    assert!(matches!(
        bridge.to_native(&invalid),
        Err(BridgeError::InvalidBlankLabel)
    ));
}

#[test]
fn invalid_storage_atoms_and_excess_owned_bytes_fail_explicitly() {
    let bridge = bridge();
    let invalid = Term::NamedNode(NamedNode::new_unchecked("relative"));
    assert!(matches!(
        bridge.view(invalid.as_ref()),
        Err(BridgeError::InvalidIri)
    ));
    let invalid = Term::Literal(Literal::new_language_tagged_literal_unchecked(
        "x",
        "not_a_tag",
    ));
    assert!(matches!(
        bridge.view(invalid.as_ref()),
        Err(BridgeError::InvalidModel(_))
    ));
    assert!(Limits::new(0, 10).is_err());
    assert!(Limits::new(1, 0).is_err());
    let limited = TermBridge::new(Iri::parse("urn:x").unwrap(), Limits::new(1, 4).unwrap());
    let large = Term::Literal(Literal::new_simple_literal("12345"));
    assert!(limited.view(large.as_ref()).is_ok());
    assert!(matches!(
        limited.to_model(large.as_ref()),
        Err(BridgeError::OwnedBytesExceeded)
    ));
    assert!(matches!(
        limited.to_native(&bridge.to_model(large.as_ref()).unwrap()),
        Err(BridgeError::OwnedBytesExceeded)
    ));
}

proptest! {
    #[test]
    fn arbitrary_lexical_text_is_never_normalized(value in ".{0,200}") {
        let bridge = bridge();
        let native = Term::Literal(Literal::new_typed_literal(value, oxrdf::vocab::xsd::DECIMAL));
        let model = bridge.to_model(native.as_ref()).unwrap();
        prop_assert_eq!(bridge.to_native(&model).unwrap(), native);
    }
}

#[cfg(not(feature = "rdf-12"))]
#[test]
fn rdf12_values_fail_explicitly_in_the_rdf11_build() {
    let bridge = bridge();
    let directional = GeneralizedTerm::Literal(rdf_structural_model::Literal::directional(
        "text",
        rdf_structural_model::LanguageTag::try_new("en".to_owned()).unwrap(),
        rdf_structural_model::BaseDirection::Ltr,
    ));
    assert!(matches!(
        bridge.to_native(&directional),
        Err(BridgeError::Rdf12Disabled)
    ));
    let iri = || GeneralizedTerm::Iri(Iri::parse("urn:x").unwrap().into());
    let triple = GeneralizedTerm::Triple(Box::new(rdf_structural_model::GeneralizedTriple::new(
        iri(),
        iri(),
        iri(),
    )));
    assert!(matches!(
        bridge.to_native(&triple),
        Err(BridgeError::Rdf12Disabled)
    ));
}
