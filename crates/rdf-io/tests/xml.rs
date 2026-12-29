//! RDF/XML, compared with Oxigraph.

mod oxigraph;

use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{
    BaseDirection, BlankNode, Dataset, GraphName, Literal, NamedNode, Quad, Term, TermRef, Triple,
    vocab::{rdf, xsd},
};
use turbo_rdf_io::{DocumentParser, DocumentWriter, ParseError, RdfSyntax, WriteError};

use oxigraph::{ours, read, w3c_files};

const BASE: &str = "http://example.org/dir/file";
const START: &str =
    "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:ex=\"urn:x:\">";

fn named(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

fn canonical(quads: &[Quad]) -> Dataset {
    let mut dataset: Dataset = quads.iter().collect();
    dataset.canonicalize(CanonicalizationAlgorithm::Unstable);
    dataset
}

/// The statements without the text of XML literals. Oxigraph declares every
/// namespace of the document in them. The expected results of the W3C, and
/// `tests/test_xml_literal_text.py`, check our text.
fn without_xml_text(quads: Vec<Quad>) -> Vec<Quad> {
    fn object(term: Term) -> Term {
        match term {
            Term::Literal(literal) if literal.datatype() == rdf::XML_LITERAL => {
                Literal::new_typed_literal("", rdf::XML_LITERAL).into()
            }
            Term::Triple(mut triple) => {
                triple.object = object(triple.object);
                Term::Triple(triple)
            }
            term => term,
        }
    }
    quads
        .into_iter()
        .map(|quad| Quad {
            object: object(quad.object),
            ..quad
        })
        .collect()
}

fn objects(body: &str) -> Vec<Term> {
    let text = format!("{START}{body}</rdf:RDF>");
    let (quads, _) = ours(RdfSyntax::RdfXml, &text, None, GraphName::DefaultGraph).unwrap();
    quads.into_iter().map(|quad| quad.object).collect()
}

#[test]
fn the_w3c_files_read_as_oxigraph_reads_them() {
    let (mut accepted, mut refused) = (0, 0);
    let mut different = Vec::new();
    for path in w3c_files(&["rdf"]) {
        let text = std::fs::read_to_string(&path).unwrap();
        let found = ours(
            RdfSyntax::RdfXml,
            &text,
            Some(BASE),
            GraphName::DefaultGraph,
        );
        let expected = read(
            RdfSyntax::RdfXml,
            &text,
            Some(BASE),
            GraphName::DefaultGraph,
        );
        match (found, expected) {
            (Ok((found, _)), Ok((quads, _))) => {
                let [found, quads] = [found, quads].map(without_xml_text);
                if canonical(&found) != canonical(&quads) || found.len() != quads.len() {
                    different.push(format!("{path:?}\n  {found:?}\n  {quads:?}"));
                }
                accepted += 1;
            }
            (Err(_), Err(_)) => refused += 1,
            // An empty XML literal, which Oxigraph refuses.
            (Ok(_), Err(error)) if error.contains("No value found for rdf:XMLLiteral") => {
                accepted += 1;
            }
            (found, expected) => {
                different.push(format!("{path:?} {:?} {:?}", found.err(), expected.err()))
            }
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
    assert!(accepted > 130 && refused > 30, "{accepted} {refused}");
}

#[test]
fn a_written_string_datatype_is_kept_also_in_triple_terms() {
    let plain = Term::from(Literal::new_simple_literal("a"));
    let typed = Term::from(Literal::new_typed_literal("a", xsd::STRING));
    let datatype = "rdf:datatype=\"http://www.w3.org/2001/XMLSchema#string\"";
    let nested = |attribute: &str| {
        format!(
            "<rdf:Description rdf:about=\"urn:s\" rdf:version=\"1.2\"><ex:p rdf:parseType=\"Triple\">\
             <rdf:Description rdf:about=\"urn:s\"><ex:p {attribute}>a</ex:p></rdf:Description>\
             </ex:p></rdf:Description>"
        )
    };
    let term = |object: &Term| {
        Term::from(Triple::new(
            named("urn:s"),
            named("urn:x:p"),
            object.clone(),
        ))
    };
    assert_eq!(
        objects(&format!(
            "<rdf:Description rdf:about=\"urn:s\" ex:q=\"a\"><ex:p>a</ex:p><ex:p {datatype}>a</ex:p></rdf:Description>"
        )),
        [plain.clone(), plain.clone(), typed.clone()]
    );
    assert_eq!(objects(&nested("")), [term(&plain)]);
    assert_eq!(objects(&nested(datatype)), [term(&typed)]);
}

#[test]
fn every_namespace_of_a_prefix_is_reported_in_document_order() {
    let node = |namespace: &str| {
        format!("<rdf:Description xmlns:again=\"{namespace}\" rdf:about=\"urn:s\"/>")
    };
    let (one, two) = (node("urn:1:"), node("urn:2:"));
    let text = format!("{START}{one}{two}{one}</rdf:RDF>");
    let (_, prefixes) = ours(RdfSyntax::RdfXml, &text, None, GraphName::DefaultGraph).unwrap();
    let again: Vec<_> = prefixes
        .iter()
        .filter(|(prefix, _)| prefix == "again")
        .map(|(_, namespace)| namespace.as_str())
        .collect();
    assert_eq!(again, ["urn:1:", "urn:2:"]);
}

#[test]
fn relative_iris_need_a_base() {
    let text = format!("{START}<rdf:Description rdf:about=\"a\" ex:p=\"v\"/></rdf:RDF>");
    let graph = GraphName::DefaultGraph;
    assert!(ours(RdfSyntax::RdfXml, &text, None, graph.clone()).is_err());
    let (quads, _) = ours(RdfSyntax::RdfXml, &text, Some(BASE), graph).unwrap();
    assert_eq!(quads[0].subject, named("http://example.org/dir/a").into());
}

#[test]
fn named_blank_nodes_keep_their_label() {
    let text = format!(
        "{START}<rdf:Description rdf:nodeID=\"x\"><ex:p><rdf:Description/></ex:p></rdf:Description></rdf:RDF>"
    );
    let (quads, _) = ours(RdfSyntax::RdfXml, &text, None, GraphName::DefaultGraph).unwrap();
    assert_eq!(quads[0].subject, BlankNode::new_unchecked("x").into());
    assert!(quads[0].object.to_string().starts_with("_:a"));
}

#[test]
fn nesting_is_bounded_without_a_stack() {
    let deep = |depth: usize| {
        let open = "<rdf:Description><ex:p>".repeat(depth);
        let close = "</ex:p></rdf:Description>".repeat(depth);
        format!("{START}{open}v{close}</rdf:RDF>")
    };
    let parse = |text: &str| {
        let mut count = 0;
        DocumentParser::new(RdfSyntax::RdfXml)
            .parse(text, |_| {
                count += 1;
                Ok::<_, ParseError>(())
            })
            .map(|_| count)
    };
    assert_eq!(parse(&deep(50_000)).unwrap(), 50_000);
    let terms = |depth: usize| {
        let open =
            "<rdf:Description rdf:about=\"urn:s\"><ex:p rdf:parseType=\"Triple\">".repeat(depth);
        let close = "</ex:p></rdf:Description>".repeat(depth);
        format!(
            "{}{open}<rdf:Description rdf:about=\"urn:s\" ex:p=\"v\"/>{close}</rdf:RDF>",
            START.replace("<rdf:RDF ", "<rdf:RDF rdf:version=\"1.2\" ")
        )
    };
    assert_eq!(parse(&terms(32)).unwrap(), 1);
    for depth in [33, 100, 5_000] {
        let parsed = parse(&terms(depth));
        assert!(
            matches!(parsed, Err(ParseError::TripleTermNesting { limit: 32 })),
            "{depth} {parsed:?}"
        );
    }
}

#[test]
fn oxigraph_reads_what_is_written() {
    let text = " tab\t <a> & \"q\" line\n return\r ]]> é \u{1F600} ";
    let mut objects: Vec<Term> = vec![
        Literal::new_simple_literal(text).into(),
        Literal::new_typed_literal("1", xsd::INTEGER).into(),
        Literal::new_language_tagged_literal_unchecked("a", "en-gb").into(),
        Literal::new_directional_language_tagged_literal_unchecked("a", "ar", BaseDirection::Rtl)
            .into(),
        Literal::new_typed_literal("<b>x</b>", rdf::XML_LITERAL).into(),
        rdf::NIL.into_owned().into(),
        named("http://example.org/é?q=1&r#f").into(),
        BlankNode::new_unchecked("x.1-é").into(),
        BlankNode::new_from_unique_id(0xa1).into(),
    ];
    let nested: Vec<Term> = objects
        .iter()
        .map(|object| {
            Triple::new(
                BlankNode::new_unchecked("n"),
                named("urn:x:q"),
                object.clone(),
            )
            .into()
        })
        .collect();
    objects.extend(nested);
    let mut quads = Vec::new();
    for subject in ["urn:s", "urn:t"] {
        for predicate in ["urn:x:p", "http://example.org/ns#r"] {
            for object in &objects {
                quads.push(Quad::new(
                    named(subject),
                    named(predicate),
                    object.clone(),
                    GraphName::DefaultGraph,
                ));
            }
        }
    }
    let mut writer = DocumentWriter::new(RdfSyntax::RdfXml);
    for quad in &quads {
        writer.write(quad).unwrap();
    }
    let document = writer.finish().unwrap();
    for found in [
        read(RdfSyntax::RdfXml, &document, None, GraphName::DefaultGraph),
        ours(RdfSyntax::RdfXml, &document, None, GraphName::DefaultGraph),
    ] {
        assert_eq!(found.unwrap().0, quads, "{document}");
    }
}

#[test]
fn what_xml_cannot_say_is_refused() {
    let quad = |predicate: &str, object: Term| {
        Quad::new(
            named("urn:s"),
            named(predicate),
            object,
            GraphName::DefaultGraph,
        )
    };
    let one = Term::from(Literal::new_simple_literal("a"));
    for quad in [
        // No XML name ends this predicate.
        quad("http://example.org/1", one),
        // XML has no way to write this character.
        quad("urn:x:p", Literal::new_simple_literal("\u{0}").into()),
        // Not an XML name.
        quad("urn:x:p", BlankNode::new_unchecked("1").into()),
    ] {
        let refused = DocumentWriter::new(RdfSyntax::RdfXml).write(&quad);
        assert!(
            matches!(refused, Err(WriteError::Unwritable(_))),
            "{refused:?} {quad}"
        );
    }
}

#[test]
fn text_is_read_whatever_encoding_it_declares() {
    let read = |declaration: &str| {
        let text = format!("{declaration}{START}</rdf:RDF>");
        ours(RdfSyntax::RdfXml, &text, None, GraphName::DefaultGraph)
    };
    for declaration in [
        "<?xml version=\"1.0\"?>",
        "\u{feff}<?xml version='1.0' encoding = 'utf-8'?>",
        "<?xml-stylesheet encoding=\"\"?>",
        "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>",
        "\u{feff}<?xml version='1.0' encoding='x-none'?>",
    ] {
        assert!(read(declaration).is_ok(), "{declaration}");
    }
    for (declaration, byte) in [
        ("<?xml version=\"1.0\" encoding=\"\"?>", 0),
        ("\u{feff}<?xml version='1.0' encoding='8859-1'?>", 3),
    ] {
        let refused = read(declaration).unwrap_err();
        let place = format!("Parser error at line 1, byte {byte}: the XML declaration names");
        assert!(refused.starts_with(&place), "{refused}");
    }
    // The codec tells what is wrong with these.
    for declaration in ["<?xml version=1.0?>", "<?xml version=\"1.0?>", "<?xml ?>"] {
        assert!(read(declaration).is_err(), "{declaration}");
    }
}

/// The literals of a document in bytes, or the error.
fn literals(
    syntax: RdfSyntax,
    document: &[u8],
    encoding: Option<&str>,
) -> Result<Vec<String>, ParseError> {
    let mut found = Vec::new();
    DocumentParser::new(syntax)
        .with_encoding(encoding.map(|name| name.parse().unwrap()))
        .parse_bytes(document, |quad| {
            if let TermRef::Literal(literal) = quad.object {
                found.push(literal.value().to_owned());
            }
            Ok::<_, ParseError>(())
        })?;
    Ok(found)
}

fn accented(declaration: &str) -> String {
    format!(
        "{declaration}{START}<rdf:Description><e:p xmlns:e=\"urn:e:\">\u{e9}</e:p>\
         </rdf:Description></rdf:RDF>"
    )
}

#[test]
fn bytes_are_read_in_the_encoding_that_they_are_in() {
    let latin = |text: &str| -> Vec<u8> {
        let byte = |c| u8::try_from(u32::from(c)).unwrap();
        text.chars().map(byte).collect()
    };
    let wide = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let named = accented("<?xml version='1.0' encoding='ISO-8859-1'?>");
    let read = |document: &[u8], given| literals(RdfSyntax::RdfXml, document, given);
    for (document, given) in [
        (latin(&named), None),
        (named.clone().into_bytes(), Some("UTF-8")),
        (latin(&accented("")), Some("ISO-8859-1")),
        (
            wide(&accented("<?xml version='1.0' encoding='UTF-16'?>")),
            None,
        ),
        (wide(&accented("<?xml version='1.0'?>")), None),
        (wide(&accented("")), None),
        (wide(&accented("")), Some("UTF-8")),
        (wide(&accented("")), Some("UTF-16")),
    ] {
        assert_eq!(read(&document, given).unwrap(), ["\u{e9}"], "{given:?}");
    }
    let wrong = wide(&accented("<?xml version='1.0' encoding='UTF-8'?>"));
    assert!(matches!(read(&wrong, None), Err(ParseError::Syntax(_))));
    assert!(read(&wide(&accented("")), Some("windows-1252")).is_err());
}

#[test]
fn bytes_that_are_not_utf_8_are_given_back() {
    for syntax in [RdfSyntax::RdfXml, RdfSyntax::Turtle] {
        let mut document = accented("").into_bytes();
        let place = document.iter().position(|byte| *byte == 0xC3).unwrap();
        document.remove(place);
        let Err(ParseError::Utf8(invalid)) = literals(syntax, &document, None) else {
            panic!("{syntax:?}");
        };
        assert_eq!(invalid.utf8_error().valid_up_to(), place);
        assert_eq!(invalid.into_bytes(), document);
    }
    let turtle = "<urn:s> <urn:p> \"\u{e9}\" .".as_bytes();
    assert_eq!(
        literals(RdfSyntax::Turtle, turtle, None).unwrap(),
        ["\u{e9}"]
    );
}
