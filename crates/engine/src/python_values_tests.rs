use oxigraph::model::{Literal, NamedNode};

use super::PythonValue;
use crate::graph::{RDF, XSD};

fn render(lexical: &str, namespace: &str, datatype: &str) -> Option<String> {
    let datatype = NamedNode::new(format!("{namespace}{datatype}")).unwrap();
    PythonValue::render(&Literal::new_typed_literal(lexical, datatype))
}

#[test]
fn converted_values_match_pyshacl_0_40_2() {
    // Expected text is pySHACL 0.40.2's stringify_literal over RDFLib 7.6.0.
    for (lexical, datatype, expected) in [
        ("P1D", "duration", Some("1 day, 0:00:00")),
        ("-P1D", "duration", Some("-1 day, 0:00:00")),
        ("P1Y2M", "duration", Some("1 years, 2 months, 0:00:00")),
        ("P14M", "duration", Some("1 years, 2 months, 0:00:00")),
        ("-P1M", "duration", Some("-1 years, 11 months, 0:00:00")),
        ("-P1Y3M", "duration", Some("-2 years, 9 months, 0:00:00")),
        ("P1DT2H30M5.5S", "duration", Some("1 day, 2:30:05.500000")),
        ("P0Y1M", "duration", Some("1 month, 0:00:00")),
        ("PT36H", "dayTimeDuration", Some("1 day, 12:00:00")),
        ("-PT1S", "duration", Some("-1 day, 23:59:59")),
        ("P1W", "duration", Some("7 days, 0:00:00")),
        ("P1Y", "yearMonthDuration", Some("1 years, 0:00:00")),
        ("Pz", "duration", None),
        (
            "2002-10-10T12:00:00",
            "dateTime",
            Some("2002-10-10 12:00:00"),
        ),
        (
            "2002-10-09T12:00:00Z",
            "dateTime",
            Some("2002-10-09 12:00:00+00:00"),
        ),
        (
            "2002-10-10T12:00:00.1234567+05:30",
            "dateTime",
            Some("2002-10-10 12:00:00.123456+05:30"),
        ),
        ("2002-02-30T12:00:00", "dateTime", None),
        ("2002-10-10T24:00:00", "dateTime", None),
        ("J3wi", "base64Binary", Some("b'\\'|\"'")),
        ("Jyc=", "base64Binary", Some("b\"''\"")),
        ("AAEC", "base64Binary", Some("b'\\x00\\x01\\x02'")),
        ("abc", "base64Binary", None),
        ("ff5C", "hexBinary", Some("b'\\xff\\\\'")),
        ("0g", "hexBinary", None),
    ] {
        assert_eq!(
            render(lexical, XSD, datatype).as_deref(),
            expected,
            "{lexical}^^xsd:{datatype}"
        );
    }
}

#[test]
fn xml_literals_convert_only_when_namespace_well_formed() {
    for (lexical, converted) in [
        ("<b>x</b>", true),
        ("plain", true),
        ("x &amp; y", true),
        ("<a:b xmlns:a=\"urn:x\"/>", true),
        ("<b>", false),
        ("<a:b/>", false),
        ("x &nbsp; y", false),
        ("<a></b>", false),
    ] {
        assert_eq!(
            render(lexical, RDF, "XMLLiteral").is_some(),
            converted,
            "{lexical}"
        );
    }
    assert_eq!(
        render("<b>x</b>", RDF, "HTML").as_deref(),
        Some("<xml.dom.minidom.DocumentFragment")
    );
}

#[test]
fn html_literals_convert_only_when_html5rdf_parses_them_strictly() {
    // RDFLib's _parse_html raises on any html5rdf strict-mode parse error, so
    // pySHACL prints no value for "<b>" (EOF with an open element).
    for (lexical, converted) in [
        ("<p>Hello</p>", true),
        ("plain", true),
        ("<b>", false),
        ("a &x b", false),
        ("<!-- a -- b -->", false),
    ] {
        assert_eq!(
            render(lexical, RDF, "HTML").as_deref(),
            converted.then_some("<xml.dom.minidom.DocumentFragment"),
            "{lexical}"
        );
    }
}
