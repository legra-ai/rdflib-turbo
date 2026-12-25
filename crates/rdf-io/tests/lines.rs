//! N-Triples and N-Quads, compared with Oxigraph.

mod oxigraph;

use ::oxigraph::io::RdfSerializer;
use oxrdf::{
    BaseDirection, BlankNode, GraphName, Literal, NamedNode, NamedOrBlankNode, Quad, Term, Triple,
    vocab::{rdf, xsd},
};
use turbo_rdf_io::{DocumentParser, DocumentWriter, ParseError, RdfSyntax};

use oxigraph::{format, ours, read, w3c_files};

fn named(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

fn written(syntax: RdfSyntax, quads: &[Quad]) -> String {
    let mut writer = DocumentWriter::new(syntax);
    for quad in quads {
        writer.write(quad).unwrap();
    }
    writer.finish().unwrap()
}

fn written_by_oxigraph(syntax: RdfSyntax, quads: &[Quad]) -> String {
    let mut writer = RdfSerializer::from_format(format(syntax)).for_writer(Vec::new());
    for quad in quads {
        writer.serialize_quad(quad).unwrap();
    }
    String::from_utf8(writer.finish().unwrap()).unwrap()
}

#[test]
fn the_w3c_files_read_as_oxigraph_reads_them() {
    let mut refused = 0;
    for path in w3c_files(&["nt", "nq"]) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let syntax = path.extension().unwrap().to_str().unwrap().parse().unwrap();
        let found = ours(syntax, &text, None, GraphName::DefaultGraph);
        let expected = read(syntax, &text, None, GraphName::DefaultGraph);
        let name = path.file_name().unwrap().to_str().unwrap();
        if let Ok(expected) = expected {
            assert_eq!(found.unwrap(), expected, "{path:?}");
        } else if text
            .lines()
            .any(|line| line.trim_start().starts_with("VERSION"))
        {
            // N-Triples 1.2 has a version line, which Oxigraph does not know.
            assert_eq!(found.is_ok(), !name.contains("bad"), "{path:?}");
        } else {
            assert!(found.is_err(), "{path:?} was accepted");
            refused += 1;
        }
    }
    assert!(refused > 20, "only {refused} negative files");
}

#[test]
fn a_written_string_datatype_is_kept_also_in_triple_terms() {
    let string = "http://www.w3.org/2001/XMLSchema#string";
    let plain = Term::from(Literal::new_simple_literal("a"));
    let typed = Term::from(Literal::new_typed_literal("a", xsd::STRING));
    assert_ne!(plain, typed);
    let text = format!(
        "<urn:s> <urn:p> \"a\" .\n\
         <urn:s> <urn:p> \"a\"^^<{string}> .\n\
         <urn:s> <urn:p> <<( <urn:s> <urn:p> \"a\" )>> .\n\
         <urn:s> <urn:p> <<( <urn:s> <urn:p> \"a\"^^<{string}> )>> .\n\
         <urn:s> <urn:p> <<( <urn:s> <urn:p> <<( <urn:s> <urn:p> \"a\"^^<{string}> )>> )>> .\n"
    );
    let nested =
        |object: &Term| Term::from(Triple::new(named("urn:s"), named("urn:p"), object.clone()));
    let (quads, _) = ours(RdfSyntax::NTriples, &text, None, GraphName::DefaultGraph).unwrap();
    let objects: Vec<_> = quads.iter().map(|quad| quad.object.clone()).collect();
    assert_eq!(
        objects,
        [
            plain.clone(),
            typed.clone(),
            nested(&plain),
            nested(&typed),
            nested(&nested(&typed)),
        ]
    );
    assert_eq!(written(RdfSyntax::NTriples, &quads), text);
}

#[test]
fn errors_name_the_line() {
    let text = "<urn:s> <urn:p> <urn:o> .\n<urn:s> <urn:p> .\n";
    let error = ours(RdfSyntax::NTriples, text, None, GraphName::DefaultGraph).unwrap_err();
    assert!(error.contains("line 2"), "{error}");
}

#[test]
fn triple_terms_nest_to_the_limit_of_the_store() {
    let document = |depth: usize| {
        let mut object = "<urn:o>".to_owned();
        for _ in 0..depth {
            object = format!("<<( <urn:s> <urn:p> {object} )>>");
        }
        format!("<urn:s> <urn:p> {object} .\n")
    };
    let text = document(32);
    let (quads, _) = ours(RdfSyntax::NQuads, &text, None, GraphName::DefaultGraph).unwrap();
    assert_eq!(written(RdfSyntax::NQuads, &quads), text);
    for depth in [33, 5000] {
        let parsed = DocumentParser::new(RdfSyntax::NTriples)
            .parse(&document(depth), |_| Ok::<_, ParseError>(()));
        assert!(
            matches!(parsed, Err(ParseError::TripleTermNesting { limit: 32 })),
            "{parsed:?}"
        );
    }
}

#[test]
fn renamed_blank_nodes_are_one_node_for_one_label() {
    let text = "_:a <urn:p> _:b _:a .\n_:b <urn:p> <<( _:a <urn:p> _:b )>> .\n";
    let mut documents = Vec::new();
    for _ in 0..2 {
        let mut quads = Vec::new();
        DocumentParser::new(RdfSyntax::NQuads)
            .rename_blank_nodes()
            .parse(text, |quad| {
                quads.push(quad.into_owned());
                Ok::<_, ParseError>(())
            })
            .unwrap();
        let NamedOrBlankNode::BlankNode(a) = quads[0].subject.clone() else {
            panic!("{quads:?}")
        };
        let NamedOrBlankNode::BlankNode(b) = quads[1].subject.clone() else {
            panic!("{quads:?}")
        };
        assert_ne!(a, b);
        assert_eq!(quads[0].object, b.clone().into());
        assert_eq!(quads[0].graph_name, a.clone().into());
        assert_eq!(
            quads[1].object,
            Triple::new(a.clone(), named("urn:p"), b).into()
        );
        documents.push(a);
    }
    assert_ne!(documents[0], documents[1]);
}

/// Statements that together have every kind of term in every place.
fn statements() -> Vec<Quad> {
    let text = "tab\t quote\" back\\ line\n return\r \u{8}\u{c}\u{0}\u{7f}\u{85} é \u{1F600}";
    let literals = [
        Literal::new_simple_literal(text),
        Literal::new_typed_literal(text, xsd::STRING),
        Literal::new_typed_literal("1", xsd::INTEGER),
        Literal::new_typed_literal("not a number", xsd::INTEGER),
        Literal::new_language_tagged_literal_unchecked("a", "en-gb"),
        Literal::new_directional_language_tagged_literal_unchecked("a", "ar", BaseDirection::Rtl),
        // RDFLib builds this one, and N-Triples cannot express it properly.
        Literal::new_typed_literal("a", rdf::LANG_STRING),
    ];
    let mut objects: Vec<Term> = literals.into_iter().map(Term::from).collect();
    objects.push(named("http://example.org/é?q#f").into());
    objects.push(BlankNode::new_unchecked("x.1-é").into());
    objects.push(BlankNode::new_from_unique_id(0xa1).into());
    // RDFLib accepts any text as a label.
    objects.push(BlankNode::new_unchecked("not a label").into());
    let nested: Vec<Term> = objects
        .iter()
        .map(|object| Triple::new(BlankNode::new_unchecked("n"), rdf::TYPE, object.clone()).into())
        .collect();
    objects.extend(nested);
    let graphs = [
        GraphName::DefaultGraph,
        named("urn:g").into(),
        BlankNode::new_unchecked("g").into(),
    ];
    let mut quads = Vec::new();
    for graph in graphs {
        for object in &objects {
            quads.push(Quad::new(
                named("urn:s"),
                named("urn:p"),
                object.clone(),
                graph.clone(),
            ));
        }
        let subject = BlankNode::new_unchecked("also not a label");
        quads.push(Quad::new(subject, named("urn:p"), named("urn:o"), graph));
    }
    quads
}

#[test]
fn every_term_is_written_as_oxigraph_writes_it() {
    let quads = statements();
    assert_eq!(
        written(RdfSyntax::NQuads, &quads),
        written_by_oxigraph(RdfSyntax::NQuads, &quads)
    );
    let triples: Vec<_> = quads
        .into_iter()
        .filter(|quad| quad.graph_name.is_default_graph())
        .collect();
    assert_eq!(
        written(RdfSyntax::NTriples, &triples),
        written_by_oxigraph(RdfSyntax::NTriples, &triples)
    );
}
