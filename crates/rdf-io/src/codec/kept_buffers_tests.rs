//! No reader waits for the buffers that all readers of the process share.

use crate::{DocumentParser, ParseError, RdfSyntax};

use super::{jsonld, line, turtle, xml};

fn count(syntax: RdfSyntax, text: &str) -> usize {
    let mut statements = 0;
    DocumentParser::new(syntax)
        .parse(text, |_| {
            statements += 1;
            Ok::<_, ParseError>(())
        })
        .unwrap();
    statements
}

/// In a forked child the locks can stay taken, because the threads that would free them
/// exist only in the parent.
#[test]
fn documents_are_read_while_the_buffers_stay_locked() {
    let _taken = (
        jsonld::BUFFERS.lock().unwrap(),
        line::BUFFERS.lock().unwrap(),
        turtle::BUFFERS.lock().unwrap(),
        xml::BUFFERS.lock().unwrap(),
    );
    for (syntax, text) in [
        (RdfSyntax::NTriples, "<urn:a> <urn:b> <urn:c> ."),
        (RdfSyntax::Turtle, "<urn:a> <urn:b> <urn:c> ."),
        (
            RdfSyntax::JsonLd,
            r#"{"@id": "urn:a", "urn:b": {"@id": "urn:c"}}"#,
        ),
        (
            RdfSyntax::RdfXml,
            r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:u="urn:"><rdf:Description rdf:about="urn:a"><u:b rdf:resource="urn:c"/></rdf:Description></rdf:RDF>"#,
        ),
    ] {
        assert_eq!(count(syntax, text), 1, "{syntax:?}");
    }
}
