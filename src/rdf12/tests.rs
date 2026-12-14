use oxigraph::model::{BaseDirection, GraphName, Literal, NamedNode, Quad, Term, TermRef, Triple};
use rdf_structural_model::MAX_TRIPLE_TERM_DEPTH;

use super::{Direction, JsonTerm, Nesting, NestingTooDeep};

fn iri(value: &str) -> NamedNode {
    NamedNode::new_unchecked(value)
}

/// A triple term nested `depth` levels deep in object position.
fn nested(depth: usize) -> Term {
    let mut term: Term = Literal::new_simple_literal("leaf").into();
    for _ in 0..depth {
        term = Triple::new(iri("urn:s"), iri("urn:p"), term).into();
    }
    term
}

#[test]
fn nesting_accepts_the_shared_limit_and_refuses_one_more() {
    let limit = MAX_TRIPLE_TERM_DEPTH.get();
    assert_eq!(limit, 32, "parsing and conversion share the model's bound");
    assert!(Nesting::check_term(nested(limit).as_ref()).is_ok());
    assert_eq!(
        Nesting::check_term(nested(limit + 1).as_ref()),
        Err(NestingTooDeep {
            depth: limit + 1,
            limit,
        })
    );
    let quad = Quad::new(
        iri("urn:a"),
        iri("urn:b"),
        nested(limit + 1),
        GraphName::DefaultGraph,
    );
    assert!(Nesting::check_quad(quad.as_ref()).is_err());
}

#[test]
fn json_terms_carry_triple_components_and_base_direction() {
    let directional = Literal::new_directional_language_tagged_literal_unchecked(
        "مرحبا",
        "ar",
        BaseDirection::Rtl,
    );
    let term: Term = Triple::new(iri("urn:s"), iri("urn:p"), directional).into();
    let text = serde_json::to_string(&JsonTerm::from(&term)).unwrap();
    assert_eq!(
        text,
        concat!(
            r#"{"type":"triple","value":{"subject":{"type":"uri","value":"urn:s"},"#,
            r#""predicate":{"type":"uri","value":"urn:p"},"#,
            r#""object":{"type":"literal","value":"مرحبا","xml:lang":"ar","its:dir":"rtl"}}}"#
        )
    );
}

#[test]
fn json_literals_keep_explicit_string_datatype() {
    let literal = Literal::new_typed_literal("x", iri("http://www.w3.org/2001/XMLSchema#string"));
    let text = serde_json::to_string(&JsonTerm::new(TermRef::from(literal.as_ref()))).unwrap();
    assert!(text.contains(r#""datatype":"http://www.w3.org/2001/XMLSchema#string""#));
}

#[test]
fn directions_round_trip_their_words() {
    for word in ["ltr", "rtl"] {
        assert_eq!(Direction::parse(word).unwrap().word(), word);
    }
    assert!(Direction::parse("LTR").is_err());
}
