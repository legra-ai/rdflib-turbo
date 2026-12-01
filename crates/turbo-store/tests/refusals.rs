//! Terms without a counterpart are refused explicitly, never rewritten.
use iri_rfc3987::Iri;
use oxigraph::model::{BlankNode, GraphName, Literal, NamedNode, TermRef};
#[cfg(not(feature = "rdf-12"))]
use rdf_structural_model::BaseDirection;
use rdf_structural_model::{
    BlankNodeId, GeneralizedGraphName, GeneralizedTerm, LanguageTag, Literal as ModelLiteral,
};
use store_facade_model::StoreIri;
use turbo_store::{
    BlankNodeScope, ExactExtension, IntoOwnedModel, OwnedTerm, TermBridge, TermBridgeError,
};

fn bridge() -> TermBridge {
    TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/refusals").expect("absolute IRI"),
    ))
}

fn iri(text: &str) -> Iri<String> {
    Iri::parse(text).expect("absolute").into()
}

#[test]
fn a_stored_relative_iri_is_refused_with_its_exact_text() {
    let bridge = bridge();
    let relative = NamedNode::new_unchecked("relative/path");
    let error = bridge
        .borrow_term(TermRef::NamedNode(relative.as_ref()))
        .unwrap_err();
    assert!(matches!(error, TermBridgeError::NotAbsoluteIri { iri } if iri == "relative/path"));
    let typed = Literal::new_typed_literal("x", NamedNode::new_unchecked("not absolute"));
    assert!(matches!(
        bridge.borrow_term(TermRef::Literal(typed.as_ref())),
        Err(TermBridgeError::NotAbsoluteIri { .. })
    ));
    assert!(matches!(
        bridge.borrow_graph_name(GraphName::NamedNode(relative).as_ref()),
        Err(TermBridgeError::NotAbsoluteIri { .. })
    ));
}

#[test]
fn a_malformed_stored_language_tag_is_refused() {
    let literal = Literal::new_language_tagged_literal_unchecked("x", "not a tag");
    assert!(matches!(
        bridge().borrow_term(TermRef::Literal(literal.as_ref())),
        Err(TermBridgeError::InvalidLanguageTag { tag }) if tag == "not a tag"
    ));
}

#[test]
fn a_language_datatype_without_its_facets_is_refused() {
    let literal = Literal::new_typed_literal("x", oxigraph::model::vocab::rdf::LANG_STRING);
    assert!(matches!(
        bridge().borrow_term(TermRef::Literal(literal.as_ref())),
        Err(TermBridgeError::Model(_))
    ));
}

#[test]
fn a_blank_node_from_another_scope_is_refused() {
    let foreign = BlankNodeId::try_new(iri("https://example.org/store/other"), "b0".to_owned())
        .expect("label");
    let error = bridge()
        .storage_term(&OwnedTerm::BlankNode(foreign.clone()))
        .unwrap_err();
    assert!(matches!(
        error,
        TermBridgeError::ForeignBlankNodeScope { scope } if scope == "https://example.org/store/other"
    ));
    assert!(matches!(
        bridge().storage_graph_name(&GeneralizedGraphName::Term(OwnedTerm::BlankNode(foreign))),
        Err(TermBridgeError::ForeignBlankNodeScope { .. })
    ));
}

#[test]
fn only_iris_and_blank_nodes_name_graphs() {
    let bridge = bridge();
    for name in [
        OwnedTerm::Literal(ModelLiteral::string("g")),
        OwnedTerm::Extension(ExactExtension::ExplicitString("g".to_owned())),
    ] {
        assert!(matches!(
            bridge.storage_graph_name(&GeneralizedGraphName::Term(name)),
            Err(TermBridgeError::InvalidGraphName)
        ));
    }
    let blank = BlankNode::new_unchecked("g");
    assert!(
        bridge
            .borrow_graph_name(GraphName::BlankNode(blank).as_ref())
            .is_ok()
    );
}

#[test]
fn a_stored_tag_the_storage_parser_accepts_but_bcp_47_refuses_is_refused() {
    // Duplicate variants: the storage parser accepts them, RFC 5646 does not.
    let stored =
        Literal::new_language_tagged_literal("x", "de-1996-1996").expect("storage accepts");
    assert!(matches!(
        bridge().borrow_term(TermRef::Literal(stored.as_ref())),
        Err(TermBridgeError::InvalidLanguageTag { tag }) if tag == "de-1996-1996"
    ));
}

#[test]
fn model_language_spelling_is_lowercased_by_storage_until_slice_4() {
    let tag = LanguageTag::try_new("en-US".to_owned()).expect("tag");
    let literal = OwnedTerm::Literal(ModelLiteral::language_tagged("x", tag));
    let stored = bridge().storage_term(&literal).expect("storage form");
    assert_eq!(stored.to_string(), "\"x\"@en-us");
    // Model language equality ignores case, so the term identity survives.
    let bridge = bridge();
    let read = bridge.borrow_term(stored.as_ref()).expect("model");
    assert_eq!(read.into_owned_model().expect("owned"), literal);
}

#[cfg(not(feature = "rdf-12"))]
#[test]
fn rdf_12_forms_are_refused_without_the_rdf_12_encoding() {
    let bridge = bridge();
    let tag = LanguageTag::try_new("ar".to_owned()).expect("tag");
    let directional = OwnedTerm::Literal(ModelLiteral::directional("x", tag, BaseDirection::Rtl));
    assert!(matches!(
        bridge.storage_term(&directional),
        Err(TermBridgeError::DirectionalLiteralsUnsupported)
    ));
    let triple = OwnedTerm::Triple(Box::new(rdf_structural_model::GeneralizedTriple::new(
        GeneralizedTerm::Iri(iri("urn:s")),
        GeneralizedTerm::Iri(iri("urn:p")),
        GeneralizedTerm::Literal(ModelLiteral::string("o")),
    )));
    assert!(matches!(
        bridge.storage_term(&triple),
        Err(TermBridgeError::TripleTermsUnsupported)
    ));
}

#[cfg(feature = "rdf-12")]
#[test]
fn a_non_standard_triple_term_is_refused() {
    let literal = GeneralizedTerm::Literal(ModelLiteral::string("literal subject"));
    let triple = OwnedTerm::Triple(Box::new(rdf_structural_model::GeneralizedTriple::new(
        literal.clone(),
        GeneralizedTerm::Iri(iri("urn:p")),
        literal.clone(),
    )));
    assert!(matches!(
        bridge().storage_term(&triple),
        Err(TermBridgeError::NonStandardTripleTerm)
    ));
    let predicate = OwnedTerm::Triple(Box::new(rdf_structural_model::GeneralizedTriple::new(
        GeneralizedTerm::Iri(iri("urn:s")),
        literal.clone(),
        literal,
    )));
    assert!(matches!(
        bridge().storage_term(&predicate),
        Err(TermBridgeError::NonStandardTripleTerm)
    ));
}
