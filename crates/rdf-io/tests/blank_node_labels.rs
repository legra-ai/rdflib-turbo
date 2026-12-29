//! The labels that a document gives its blank nodes, where they are kept.
//!
//! Some codecs reserve labels that start with `_-` for nodes without a name,
//! and call a document's own `_:_-7` something else. Nobody should see that.

#[allow(dead_code)]
mod oxigraph;

use std::collections::BTreeSet;

use oxrdf::{GraphName, NamedOrBlankNode, Term};
use turbo_rdf_io::RdfSyntax;

use oxigraph::ours;

/// Labels that look like made ones, or like changed ones, and ordinary ones.
const LABELS: [&str; 7] = ["_-7", "_-d_-7", "_-d_-d_-7", "_-x612e", "_-", "x", "é"];

const XML: &str =
    r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:">"#;

/// Every label as a subject and as an object, and a node without a name
/// before, between and after them.
fn document(syntax: RdfSyntax, labels: &[&str]) -> String {
    let each = |unnamed: &str, named: &dyn Fn(&str) -> String| {
        let named: Vec<_> = labels.iter().map(|label| named(label)).collect();
        format!("{unnamed}{}{unnamed}", named.join(unnamed))
    };
    match syntax {
        RdfSyntax::NTriples | RdfSyntax::NQuads => {
            each("", &|label| format!("_:{label} <urn:p> _:{label} .\n"))
        }
        RdfSyntax::Turtle | RdfSyntax::N3 | RdfSyntax::TriG => {
            each("[] <urn:p> ( [] ) .\n", &|label| {
                format!("_:{label} <urn:p> _:{label} .\n")
            })
        }
        RdfSyntax::RdfXml => {
            let nodes = each(
                r#"<rdf:Description><e:p rdf:parseType="Resource"/></rdf:Description>"#,
                &|label| {
                    format!(
                        r#"<rdf:Description rdf:nodeID="{label}"><e:p rdf:nodeID="{label}"/></rdf:Description>"#
                    )
                },
            );
            format!("{XML}{nodes}</rdf:RDF>")
        }
        RdfSyntax::JsonLd => {
            let nodes = labels
                .iter()
                .map(|label| {
                    format!(r#"{{"@id":"_:{label}","urn:p":[{{"@id":"_:{label}"}},{{}}]}}"#)
                })
                .collect::<Vec<_>>();
            format!(r#"[{{"urn:p":1}},{}]"#, nodes.join(","))
        }
    }
}

/// The nodes that are the object of a statement about themselves: the named
/// ones of [`document`].
fn named_nodes(syntax: RdfSyntax, text: &str) -> BTreeSet<String> {
    let (quads, _) = ours(syntax, text, None, GraphName::DefaultGraph)
        .unwrap_or_else(|error| panic!("{syntax:?}: {error}"));
    quads
        .into_iter()
        .filter_map(|quad| match (quad.subject, quad.object) {
            (NamedOrBlankNode::BlankNode(subject), Term::BlankNode(object))
                if subject == object =>
            {
                Some(subject.into_string())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_label_that_is_kept_is_the_one_in_the_document() {
    let expected: BTreeSet<_> = LABELS.map(str::to_owned).into();
    for syntax in [
        RdfSyntax::NTriples,
        RdfSyntax::NQuads,
        RdfSyntax::Turtle,
        RdfSyntax::TriG,
        RdfSyntax::N3,
        RdfSyntax::RdfXml,
        RdfSyntax::JsonLd,
    ] {
        let text = document(syntax, &LABELS);
        assert_eq!(named_nodes(syntax, &text), expected, "{syntax:?}\n{text}");
    }
}

#[test]
fn a_label_of_rdf_xml_may_end_with_a_dot() {
    let text = document(RdfSyntax::RdfXml, &["a.", "_-x612e", "_-a."]);
    let expected = ["a.", "_-x612e", "_-a."].map(str::to_owned).into();
    assert_eq!(named_nodes(RdfSyntax::RdfXml, &text), expected);
}

#[test]
fn a_label_of_json_ld_may_be_one_that_no_other_syntax_can_write() {
    let labels = [
        "a b",
        "a:b",
        "a.",
        "0",
        "_-x612062",
        "_-a b",
        "b0",
        "bx",
        "g0",
    ];
    let text = document(RdfSyntax::JsonLd, &labels);
    let expected = labels.map(str::to_owned).into();
    assert_eq!(named_nodes(RdfSyntax::JsonLd, &text), expected);
}

#[test]
fn a_named_graph_keeps_its_label_too() {
    for label in LABELS {
        let text = format!("_:{label} {{ [] <urn:p> _:{label} }}");
        let (quads, _) = ours(RdfSyntax::TriG, &text, None, GraphName::DefaultGraph).unwrap();
        let [quad] = quads.as_slice() else {
            panic!("{text}: {quads:?}")
        };
        assert_eq!(quad.graph_name.to_string(), format!("_:{label}"));
        assert_eq!(quad.object.to_string(), format!("_:{label}"));
    }
}
