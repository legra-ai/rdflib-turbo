//! No reader waits for the buffers that all readers of the process share.

use std::sync::Mutex;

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

const DOCUMENTS: [(RdfSyntax, &str); 4] = [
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
];

#[test]
fn documents_are_read_while_the_buffers_stay_locked() {
    let _taken = (
        jsonld::BUFFERS.get(Mutex::default).lock().unwrap(),
        line::BUFFERS.get(Mutex::default).lock().unwrap(),
        turtle::BUFFERS.get(Mutex::default).lock().unwrap(),
        xml::BUFFERS.get(Mutex::default).lock().unwrap(),
    );
    for (syntax, text) in DOCUMENTS {
        assert_eq!(count(syntax, text), 1, "{syntax:?}");
    }
}

/// Another thread can have changed the buffers while the system copied them.
#[cfg(unix)]
#[test]
fn a_forked_child_never_takes_the_buffers_of_its_parent() {
    fn kept() -> [bool; 4] {
        [
            line::BUFFERS.get(Mutex::default).lock().unwrap().is_some(),
            turtle::BUFFERS
                .get(Mutex::default)
                .lock()
                .unwrap()
                .is_some(),
            jsonld::BUFFERS
                .get(Mutex::default)
                .lock()
                .unwrap()
                .is_some(),
            xml::BUFFERS.get(Mutex::default).lock().unwrap().is_some(),
        ]
    }
    turbo_forks::watch().unwrap();
    assert!(turbo_forks::in_a_child(|| {
        // The other tests of the parent may use its buffers, so the child is a parent too.
        let read = || {
            DOCUMENTS
                .iter()
                .all(|(syntax, text)| count(*syntax, text) == 1)
        };
        read()
            && kept() == [true; 4]
            && turbo_forks::in_a_child(|| kept() == [false; 4] && read() && kept() == [true; 4])
            && kept() == [true; 4]
    }));
}
