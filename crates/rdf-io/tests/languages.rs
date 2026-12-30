//! Every syntax keeps the case of a language tag, in reading and in writing.

use oxrdf::{BaseDirection, BlankNode, GraphName, Literal, NamedNode, Quad, Term, Triple};
use turbo_rdf_io::{DocumentParser, DocumentWriter, ParseError, RdfSyntax};

const SYNTAXES: [RdfSyntax; 7] = [
    RdfSyntax::NTriples,
    RdfSyntax::NQuads,
    RdfSyntax::Turtle,
    RdfSyntax::TriG,
    RdfSyntax::N3,
    RdfSyntax::RdfXml,
    RdfSyntax::JsonLd,
];

fn read(syntax: RdfSyntax, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    DocumentParser::new(syntax)
        .parse(text, |quad| {
            found.push(quad.object.to_string());
            Ok::<_, ParseError>(())
        })
        .unwrap_or_else(|error| panic!("{syntax:?}: {error}\n{text}"));
    found.sort();
    found
}

/// Literals whose text looks like the end of another one.
fn objects() -> Vec<Term> {
    let mut objects = Vec::new();
    for tag in ["en-GB", "en-gb", "sr-Latn-RS", "x-Private-Long-Subtag"] {
        for value in ["a", "\"@en-gb", "b\"@en-gb <urn:g> .\n"] {
            let value = format!("{value}{tag}");
            objects.push(Literal::new_language_tagged_literal_unchecked(&value, tag).into());
            objects.push(
                Literal::new_directional_language_tagged_literal_unchecked(
                    &value,
                    tag,
                    BaseDirection::Ltr,
                )
                .into(),
            );
        }
    }
    objects
}

fn written(syntax: RdfSyntax, objects: &[Term], graph: &GraphName) -> String {
    let mut writer = DocumentWriter::new(syntax);
    let node = NamedNode::new_unchecked("urn:x:p");
    for object in objects {
        writer
            .write(&Quad::new(
                node.clone(),
                node.clone(),
                object.clone(),
                graph.clone(),
            ))
            .unwrap();
    }
    writer.finish().unwrap()
}

fn texts(objects: &[Term]) -> Vec<String> {
    let mut texts: Vec<_> = objects.iter().map(ToString::to_string).collect();
    texts.sort();
    texts
}

#[test]
fn every_syntax_writes_and_reads_the_case_of_a_tag() {
    for syntax in SYNTAXES {
        let objects = objects();
        let text = written(syntax, &objects, &GraphName::DefaultGraph);
        assert_eq!(read(syntax, &text), texts(&objects), "{syntax:?}\n{text}");
    }
}

#[test]
fn lines_keep_the_case_in_triple_terms_and_before_any_graph_name() {
    let node = NamedNode::new_unchecked("urn:x:p");
    let mut objects = objects();
    for _ in 0..2 {
        let nested: Vec<_> = objects
            .iter()
            .map(|object| Triple::new(node.clone(), node.clone(), object.clone()).into())
            .collect();
        objects.extend(nested);
    }
    for graph in [
        GraphName::DefaultGraph,
        NamedNode::new_unchecked("urn:g").into(),
        BlankNode::new_unchecked("en-gb").into(),
    ] {
        let text = written(RdfSyntax::NQuads, &objects, &graph);
        assert_eq!(read(RdfSyntax::NQuads, &text), texts(&objects), "{graph}");
    }
}

#[test]
fn a_graph_name_that_looks_like_a_tag_stays_as_it_is() {
    // RDFLib lets a program make such an IRI.
    let graph = NamedNode::new_unchecked("urn:g\"@en-gb").into();
    let object = Literal::new_language_tagged_literal_unchecked("a", "en-GB").into();
    assert_eq!(
        written(RdfSyntax::NQuads, &[object], &graph),
        "<urn:x:p> <urn:x:p> \"a\"@en-GB <urn:g\"@en-gb> .\n"
    );
}

#[test]
fn json_ld_keeps_the_case_in_each_place_for_a_language() {
    for (place, text) in [
        (
            "the default of a context",
            r#"{"@context":{"@language":"en-GB"},"@id":"urn:x:s","urn:x:p":"a"}"#,
        ),
        (
            "a term definition",
            r#"{"@context":{"p":{"@id":"urn:x:p","@language":"en-GB"}},"@id":"urn:x:s","p":"a"}"#,
        ),
        (
            "a value",
            r#"{"@id":"urn:x:s","urn:x:p":{"@value":"a","@language":"en-GB"}}"#,
        ),
        (
            "a key of a language map",
            r#"{"@context":{"p":{"@id":"urn:x:p","@container":"@language"}},"@id":"urn:x:s","p":{"en-GB":"a"}}"#,
        ),
    ] {
        assert_eq!(read(RdfSyntax::JsonLd, text), [r#""a"@en-GB"#], "{place}");
    }
}
