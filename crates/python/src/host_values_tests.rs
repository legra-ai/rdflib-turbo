use pyshacl_turbo_engine::oxigraph::model::vocab::xsd;
use pyshacl_turbo_engine::oxigraph::model::*;

use crate::host_values::{in_rdf_syntax, returned};

fn check(text: &str, datatype: NamedNodeRef<'_>, expected: &str) {
    assert_eq!(
        in_rdf_syntax(Literal::new_typed_literal(text, datatype).into()),
        Literal::new_typed_literal(expected, datatype).into(),
        "{text}"
    );
}

#[test]
fn values_in_pythons_own_spelling_are_rewritten() {
    check("True", xsd::BOOLEAN, "true");
    check("False", xsd::BOOLEAN, "false");
    for datatype in [xsd::DOUBLE, xsd::FLOAT] {
        check("inf", datatype, "INF");
        check("-inf", datatype, "-INF");
        check("nan", datatype, "NaN");
    }
}

#[test]
fn decimals_lose_their_exponent_and_keep_their_value() {
    for (text, expected) in [
        ("1e-07", "0.0000001"),
        ("-1.25e-07", "-0.000000125"),
        ("1E+3", "1000"),
        ("1.5e+16", "15000000000000000"),
        ("1.2345E+2", "123.45"),
        ("12.5E-1", "1.25"),
        ("12.5E-2", "0.125"),
        ("0E-10", "0.0000000000"),
    ] {
        check(text, xsd::DECIMAL, expected);
    }
    // Too long to write out, or no number.
    for text in [
        "1E+999999999",
        "1E+99999999999",
        "e5",
        "1e",
        "1.é5e2",
        "+1e2",
    ] {
        check(text, xsd::DECIMAL, text);
    }
}

#[test]
fn other_values_stay_as_they_are() {
    for (text, datatype) in [
        ("true", xsd::BOOLEAN),
        ("TRUE", xsd::BOOLEAN),
        ("5", xsd::BOOLEAN),
        ("True", xsd::INTEGER),
        ("True", xsd::STRING),
        ("inf", xsd::STRING),
        ("1e+16", xsd::DOUBLE),
        ("1e+16", xsd::INTEGER),
        ("1.50", xsd::DECIMAL),
        ("Infinity", xsd::DECIMAL),
        ("nan", xsd::DECIMAL),
        ("2020-01-02T00:00:00+00:00", xsd::DATE_TIME),
    ] {
        check(text, datatype, text);
    }
    let name = Term::from(NamedNode::new_unchecked("urn:ex:True"));
    assert_eq!(in_rdf_syntax(name.clone()), name);
}

#[test]
fn an_argument_given_back_stays_the_same_term_if_the_engine_can_read_it() {
    for (text, datatype, expected) in [
        ("inf", xsd::DOUBLE, "inf"),
        ("nan", xsd::FLOAT, "nan"),
        ("True", xsd::BOOLEAN, "true"),
        ("1e-07", xsd::DECIMAL, "0.0000001"),
        ("True", xsd::STRING, "True"),
    ] {
        let term = Term::from(Literal::new_typed_literal(text, datatype));
        assert_eq!(
            returned(term.clone(), &[None, Some(term)]),
            Literal::new_typed_literal(expected, datatype).into(),
            "{text}"
        );
    }
}
