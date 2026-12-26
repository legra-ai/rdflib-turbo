//! The parts that every syntax shares, and the paths that moved first.

mod oxigraph;

use std::path::Path;

use oxrdf::{GraphName, NamedNode, Quad};
use turbo_rdf_io::{DocumentParser, DocumentWriter, ParseError, RdfSyntax, WriteError};

use oxigraph::{ours, read};

#[test]
fn rdflib_names_select_a_syntax() {
    for (names, syntax) in [
        (["turtle", "ttl"], RdfSyntax::Turtle),
        (["nt", "ntriples"], RdfSyntax::NTriples),
        (["nquads", "nq"], RdfSyntax::NQuads),
        (["trig", "trig"], RdfSyntax::TriG),
        (["xml", "rdfxml"], RdfSyntax::RdfXml),
        (["n3", "n3"], RdfSyntax::N3),
        (["json-ld", "jsonld"], RdfSyntax::JsonLd),
    ] {
        assert_eq!(names.map(str::parse), [Ok(syntax), Ok(syntax)]);
    }
    assert_eq!(
        "trix".parse::<RdfSyntax>().unwrap_err().to_string(),
        "Unsupported RDF format: trix"
    );
}

#[test]
fn the_built_in_axioms_are_the_statements_oxigraph_reads() {
    let tables = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/owlrl-7.6.2-axioms");
    let mut checked = 0;
    for entry in std::fs::read_dir(tables).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "nt") {
            let text = std::fs::read_to_string(&path).unwrap();
            let expected = read(RdfSyntax::NTriples, &text, None, GraphName::DefaultGraph);
            let axioms = ours(RdfSyntax::NTriples, &text, None, GraphName::DefaultGraph);
            assert!(axioms.is_ok());
            assert_eq!(axioms, expected, "{path:?}");
            checked += 1;
        }
    }
    assert_eq!(checked, 4);
}

#[test]
fn n3_statements_and_refusals_are_those_of_oxigraph() {
    let graph: GraphName = NamedNode::new_unchecked("urn:g").into();
    for text in [
        "@prefix ex: <urn:x:> . ex:s ex:p 1, \"a\", \"a\"^^<http://www.w3.org/2001/XMLSchema#string>, \"b\"@EN .",
        "@prefix : <#> . @prefix q: </q/> . :s a q:T ; :p _:x , <rel> .",
        "<urn:s> => <urn:o> . <urn:a> = <urn:b> .",
        "<urn:s> <urn:p> <<( <urn:a> <urn:b> _:c )>> .",
        // RDF has no place for these.
        "\"literal\" <urn:p> <urn:o> .",
        "<urn:s> \"literal\" <urn:o> .",
        "<urn:s> _:p <urn:o> .",
        "?x <urn:p> <urn:o> .",
        "<urn:s> ?p <urn:o> .",
        "<urn:s> <urn:p> ?o .",
        "<urn:s> <urn:p> .",
    ] {
        let base = Some("http://example.org/doc");
        let expected = read(RdfSyntax::N3, text, base, graph.clone());
        assert_eq!(
            ours(RdfSyntax::N3, text, base, graph.clone()),
            expected,
            "{text}"
        );
    }
}

#[test]
fn n3_blank_nodes_are_renamed_together_and_apart_from_other_documents() {
    let text = "_:x <urn:p> _:x , _:y . { _:x <urn:q> _:z } <urn:p> _:y .";
    let mut runs = Vec::new();
    for _ in 0..2 {
        let mut quads = Vec::new();
        DocumentParser::new(RdfSyntax::N3)
            .rename_blank_nodes()
            .parse(text, |quad| {
                quads.push(quad.into_owned());
                Ok::<_, ParseError>(())
            })
            .unwrap();
        assert_eq!(
            quads[0].subject,
            quads[0].object.clone().try_into().unwrap()
        );
        assert_ne!(quads[0].object, quads[1].object);
        assert!(!quads[0].to_string().contains("_:x "));
        runs.push(quads);
    }
    assert_ne!(runs[0][0].subject, runs[1][0].subject);
}

#[test]
fn a_bad_base_iri_and_a_named_graph_are_told_apart() {
    for syntax in [RdfSyntax::Turtle, RdfSyntax::N3, RdfSyntax::RdfXml] {
        let parsed = DocumentParser::new(syntax)
            .with_base_iri(Some("not an IRI"))
            .parse("", |_| Ok::<_, ParseError>(()));
        assert!(matches!(parsed, Err(ParseError::BaseIri(_))), "{parsed:?}");
    }
    for (syntax, text) in [
        (RdfSyntax::NQuads, "<urn:s> <urn:p> <urn:o> <urn:g> ."),
        (RdfSyntax::TriG, "<urn:g> { <urn:s> <urn:p> <urn:o> }"),
    ] {
        let parsed = DocumentParser::new(syntax)
            .without_named_graphs()
            .parse(text, |_| Ok::<_, ParseError>(()));
        assert_eq!(
            parsed.unwrap_err().to_string(),
            "Named graphs are not allowed"
        );
    }
}

#[test]
fn graph_syntaxes_refuse_statements_of_a_named_graph() {
    let quad = Quad::new(
        NamedNode::new_unchecked("urn:s"),
        NamedNode::new_unchecked("urn:p"),
        NamedNode::new_unchecked("urn:o"),
        NamedNode::new_unchecked("urn:g"),
    );
    for syntax in [
        RdfSyntax::Turtle,
        RdfSyntax::NTriples,
        RdfSyntax::RdfXml,
        RdfSyntax::N3,
    ] {
        let refused = DocumentWriter::new(syntax).write(&quad);
        assert!(matches!(refused, Err(WriteError::NamedGraph)));
    }
    for syntax in [RdfSyntax::NQuads, RdfSyntax::TriG, RdfSyntax::JsonLd] {
        let mut writer = DocumentWriter::new(syntax);
        writer.write(&quad).unwrap();
        assert!(writer.finish().unwrap().contains("urn:g"));
    }
}

#[test]
fn a_formula_with_statements_needs_a_place_for_them() {
    let read = |parser: DocumentParser<'_>, text: &str| {
        let mut graphs = Vec::new();
        parser
            .parse(text, |quad| {
                graphs.push(quad.graph_name.into_owned());
                Ok::<_, ParseError>(())
            })
            .map(|_| graphs)
    };
    let formula = "<urn:s> <urn:p> { <urn:a> <urn:b> <urn:c> } .";
    let empty = "<urn:s> <urn:p> {} .";
    let parser = || DocumentParser::new(RdfSyntax::N3);
    assert_eq!(read(parser(), formula).unwrap().len(), 2);
    for single in [parser().without_formulas(), parser().without_named_graphs()] {
        let error = read(single.clone(), formula).unwrap_err();
        assert!(matches!(&error, ParseError::Syntax(text) if text.contains("formulas")));
        assert_eq!(read(single, empty).unwrap(), [GraphName::DefaultGraph]);
    }
}
