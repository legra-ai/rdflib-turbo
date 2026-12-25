//! Turtle and TriG, compared with Oxigraph.

mod oxigraph;

use std::fmt::Write;

use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{
    BaseDirection, BlankNode, Dataset, GraphName, Literal, NamedNode, Quad, Term, Triple,
    vocab::{rdf, xsd},
};
use turbo_rdf_io::{DocumentParser, DocumentWriter, ParseError, RdfSyntax, WriteError};

use oxigraph::{ours, read, w3c_files};

const BASE: &str = "https://example.org/a/b?q";

fn named(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

/// Statements up to the names of blank nodes.
fn canonical(quads: &[Quad]) -> Dataset {
    let mut dataset: Dataset = quads.iter().collect();
    dataset.canonicalize(CanonicalizationAlgorithm::Unstable);
    dataset
}

#[test]
fn the_w3c_files_read_as_oxigraph_reads_them() {
    let (mut accepted, mut refused) = (0, 0);
    for path in w3c_files(&["ttl", "trig"]) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let syntax = path.extension().unwrap().to_str().unwrap().parse().unwrap();
        let found = ours(syntax, &text, Some(BASE), GraphName::DefaultGraph);
        match read(syntax, &text, Some(BASE), GraphName::DefaultGraph) {
            Ok((quads, prefixes)) => {
                let (found, declared) = found.unwrap_or_else(|error| panic!("{path:?}: {error}"));
                assert_eq!(found.len(), quads.len(), "{path:?}");
                assert_eq!(canonical(&found), canonical(&quads), "{path:?}");
                assert_eq!(declared, prefixes, "{path:?}");
                accepted += 1;
            }
            Err(error) => {
                assert!(found.is_err(), "{path:?} was accepted, not {error}");
                refused += 1;
            }
        }
    }
    assert!(accepted > 300 && refused > 100, "{accepted} {refused}");
}

#[test]
fn a_written_string_datatype_is_kept_also_in_triple_terms() {
    let text = "@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n\
                <urn:s> <urn:p> \"a\", \"a\"^^xsd:string, <<( <urn:s> <urn:p> \"a\" )>>,\n\
                <<( <urn:s> <urn:p> \"a\"^^xsd:string )>>, 1, 1.0, 1e0, true, 'b'@EN-gb .";
    let plain = Term::from(Literal::new_simple_literal("a"));
    let typed = Term::from(Literal::new_typed_literal("a", xsd::STRING));
    let nested =
        |object: &Term| Term::from(Triple::new(named("urn:s"), named("urn:p"), object.clone()));
    let (quads, _) = ours(RdfSyntax::Turtle, text, None, GraphName::DefaultGraph).unwrap();
    let objects: Vec<_> = quads.iter().map(|quad| quad.object.clone()).collect();
    assert_eq!(
        objects,
        [
            plain.clone(),
            typed.clone(),
            nested(&plain),
            nested(&typed),
            Literal::new_typed_literal("1", xsd::INTEGER).into(),
            Literal::new_typed_literal("1.0", xsd::DECIMAL).into(),
            Literal::new_typed_literal("1e0", xsd::DOUBLE).into(),
            Literal::new_typed_literal("true", xsd::BOOLEAN).into(),
            Literal::new_language_tagged_literal_unchecked("b", "en-gb").into(),
        ]
    );
}

#[test]
fn named_blank_nodes_keep_their_label_and_others_get_one_of_their_own() {
    let text = "_:x <urn:p> [ <urn:p> _:x ], ( _:x ) .";
    let mut anonymous = Vec::new();
    for _ in 0..2 {
        let (quads, _) = ours(RdfSyntax::Turtle, text, None, GraphName::DefaultGraph).unwrap();
        let x = BlankNode::new_unchecked("x");
        assert_eq!(
            quads
                .iter()
                .filter(|q| q.object == x.clone().into())
                .count(),
            2
        );
        anonymous.extend(
            quads
                .into_iter()
                .filter(|quad| quad.subject != x.clone().into())
                .map(|quad| quad.subject.to_string()),
        );
    }
    anonymous.sort();
    anonymous.dedup();
    assert_eq!(anonymous.len(), 4, "{anonymous:?}");
    // The label is a name in RDF/XML and SPARQL too.
    assert!(anonymous.iter().all(|label| label.starts_with("_:a")));
}

#[test]
fn an_empty_named_graph_has_no_statement() {
    let text = "<urn:g> { } <urn:h> { <urn:s> <urn:p> <urn:o> }";
    let (quads, _) = ours(RdfSyntax::TriG, text, None, GraphName::DefaultGraph).unwrap();
    assert_eq!(quads.len(), 1);
}

#[test]
fn relative_iris_need_a_base() {
    let found = ours(
        RdfSyntax::Turtle,
        "<s> <p> <o> .",
        None,
        GraphName::DefaultGraph,
    );
    assert!(found.is_err());
    for base in ["http://example.org/é", "file:///tmp/a%20b.ttl", "urn:x"] {
        let graph = GraphName::DefaultGraph;
        assert_eq!(
            ours(
                RdfSyntax::Turtle,
                "<#s> <#p> <#o> .",
                Some(base),
                graph.clone()
            ),
            read(RdfSyntax::Turtle, "<#s> <#p> <#o> .", Some(base), graph)
        );
    }
}

#[test]
fn nesting_uses_no_stack() {
    let nested = |open: &str, close: &str, depth: usize| {
        format!(
            "<urn:s> <urn:p> {}<urn:o>{} .",
            open.repeat(depth),
            close.repeat(depth)
        )
    };
    let count = |text: &str| {
        let mut count = 0;
        DocumentParser::new(RdfSyntax::Turtle)
            .parse(text, |_| {
                count += 1;
                Ok::<_, ParseError>(())
            })
            .map(|_| count)
    };
    for depth in [10_000, 200_000] {
        assert_eq!(
            count(&nested("[ <urn:p> ", " ]", depth)).unwrap(),
            depth + 1
        );
        assert_eq!(count(&nested("(", ")", depth)).unwrap(), 2 * depth + 1);
    }
    let (open, close) = ("<<( <urn:s> <urn:p> ", " )>>");
    assert_eq!(count(&nested(open, close, 32)).unwrap(), 1);
    for depth in [33, 20_000] {
        assert!(matches!(
            count(&nested(open, close, depth)),
            Err(ParseError::TripleTermNesting { limit: 32 })
        ));
    }
}

/// Statements with every kind of term that Turtle can write.
fn statements(graphs: &[GraphName]) -> Vec<Quad> {
    let text = "tab\t \"\"\" back\\ line\n return\r \u{8}\u{c}\u{0}\u{7f}\u{85} é \u{1F600}\"";
    let mut objects: Vec<Term> = vec![
        Literal::new_simple_literal(text).into(),
        Literal::new_typed_literal(text, xsd::STRING).into(),
        Literal::new_typed_literal("1", xsd::INTEGER).into(),
        Literal::new_typed_literal("1.", xsd::DECIMAL).into(),
        Literal::new_typed_literal("not a number", xsd::INTEGER).into(),
        Literal::new_typed_literal("true", xsd::BOOLEAN).into(),
        Literal::new_language_tagged_literal_unchecked("a", "en-gb").into(),
        Literal::new_directional_language_tagged_literal_unchecked("a", "ar", BaseDirection::Rtl)
            .into(),
        rdf::NIL.into_owned().into(),
        named("http://example.org/é?q#f").into(),
        BlankNode::new_unchecked("x.1-é").into(),
        BlankNode::new_from_unique_id(0xa1).into(),
    ];
    let nested: Vec<Term> = objects
        .iter()
        .map(|object| Triple::new(BlankNode::new_unchecked("n"), rdf::TYPE, object.clone()).into())
        .collect();
    objects.extend(nested);
    let mut quads = Vec::new();
    for graph in graphs {
        for subject in ["urn:s", "urn:t"] {
            for predicate in ["urn:p", "urn:q"] {
                for object in &objects {
                    quads.push(Quad::new(
                        named(subject),
                        named(predicate),
                        object.clone(),
                        graph.clone(),
                    ));
                }
            }
        }
    }
    quads
}

#[test]
fn oxigraph_reads_what_is_written() {
    let all = [
        GraphName::DefaultGraph,
        named("urn:g").into(),
        BlankNode::new_unchecked("g").into(),
        GraphName::DefaultGraph,
    ];
    for (syntax, reader, graphs) in [
        (RdfSyntax::Turtle, RdfSyntax::Turtle, &all[..1]),
        (RdfSyntax::TriG, RdfSyntax::TriG, &all[..]),
        (RdfSyntax::N3, RdfSyntax::Turtle, &all[..1]),
    ] {
        let quads = statements(graphs);
        let mut writer = DocumentWriter::new(syntax);
        for quad in &quads {
            writer.write(quad).unwrap();
        }
        let text = writer.finish().unwrap();
        let (found, _) = read(reader, &text, None, GraphName::DefaultGraph).unwrap();
        assert_eq!(found, quads, "{text}");
        let (found, _) = ours(reader, &text, None, GraphName::DefaultGraph).unwrap();
        assert_eq!(found, quads, "{text}");
    }
}

#[test]
fn a_term_without_syntax_is_refused() {
    let mut quads = vec![Quad::new(
        named("urn:s"),
        named("urn:p"),
        BlankNode::new_unchecked("not a label"),
        GraphName::DefaultGraph,
    )];
    let langless = Literal::new_typed_literal("a", rdf::LANG_STRING);
    quads.push(Quad::new(
        named("urn:s"),
        named("urn:p"),
        langless,
        GraphName::DefaultGraph,
    ));
    for quad in &quads {
        for syntax in [RdfSyntax::Turtle, RdfSyntax::TriG] {
            let refused = DocumentWriter::new(syntax).write(quad);
            assert!(
                matches!(refused, Err(WriteError::Unwritable(_))),
                "{refused:?}"
            );
        }
    }
}

/// Documents put together from fragments in every order, most of them wrong.
#[test]
fn mixed_fragments_are_accepted_and_refused_as_by_oxigraph() {
    let fragments = [
        "<urn:s>",
        "ex:a",
        "_:b",
        "a",
        "\"x\"",
        "'y'@en",
        "1.5",
        "true",
        "[",
        "]",
        "(",
        ")",
        ".",
        ";",
        ",",
        "<<(",
        ")>>",
        "{|",
        "|}",
        "~",
        "@prefix ex: <urn:x:> .",
        "<#r>",
        "\"z\"^^ex:t",
        "ex:b.c",
        "# note\n",
    ];
    // A fixed linear congruential sequence: the same documents in every run.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(state >> 33).unwrap() % bound
    };
    let mut accepted = 0;
    for _ in 0..20_000 {
        let mut text = String::from("PREFIX ex: <urn:x:>\n<urn:s> ex:p ");
        for _ in 0..next(7) {
            write!(text, "{} ", fragments[next(fragments.len())]).unwrap();
        }
        text.push_str(["", ".", "ex:o ."][next(3)]);
        let found = ours(
            RdfSyntax::Turtle,
            &text,
            Some(BASE),
            GraphName::DefaultGraph,
        );
        match read(
            RdfSyntax::Turtle,
            &text,
            Some(BASE),
            GraphName::DefaultGraph,
        ) {
            Ok((quads, _)) => {
                let (found, _) = found.unwrap_or_else(|error| panic!("{text}: {error}"));
                assert_eq!(canonical(&found), canonical(&quads), "{text}");
                accepted += 1;
            }
            Err(error) => assert!(found.is_err(), "accepted, not {error}: {text}"),
        }
    }
    assert!(accepted > 500, "{accepted}");
}
