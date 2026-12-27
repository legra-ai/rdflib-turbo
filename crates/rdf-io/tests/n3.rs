//! N3, compared with Oxigraph where both read the same language.

mod oxigraph;

use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{BlankNode, Dataset, GeneralizedQuad, GraphName, NamedNode, Quad, Term};
use turbo_rdf_io::{DocumentParser, ParseError, RdfSyntax};

use oxigraph::{ours, read, w3c_files};

const BASE: &str = "https://example.org/a/b?q";

/// Statements up to the names of blank nodes.
fn canonical(quads: &[Quad]) -> Dataset {
    let mut dataset: Dataset = quads.iter().collect();
    dataset.canonicalize(CanonicalizationAlgorithm::Unstable);
    dataset
}

fn generalized(text: &str) -> Result<Vec<GeneralizedQuad>, String> {
    let mut quads = Vec::new();
    DocumentParser::new(RdfSyntax::N3)
        .rename_blank_nodes()
        .parse_generalized(text, |quad| {
            quads.push(quad.into_owned());
            Ok::<_, ParseError>(())
        })
        .map(|_| quads)
        .map_err(|error| error.to_string())
}

/// Turtle is N3. Oxigraph's N3 parser does not read RDF 1.2, so its Turtle
/// parser is the check for that.
#[test]
fn the_w3c_turtle_files_read_as_oxigraph_reads_them() {
    let (mut turtle_11, mut turtle_12, mut only_n3) = (0, 0, 0);
    for path in w3c_files(&["ttl"]) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let graph = GraphName::DefaultGraph;
        let found = ours(RdfSyntax::N3, &text, Some(BASE), graph.clone());
        let as_n3 = read(RdfSyntax::N3, &text, Some(BASE), graph.clone());
        let as_turtle = read(RdfSyntax::Turtle, &text, Some(BASE), graph);
        if let Ok((quads, prefixes)) = as_n3 {
            if name.starts_with("nt-ttl12-langdir-bad-") {
                assert!(found.unwrap_err().contains("language tag"), "{name}");
                continue;
            }
            let (found, declared) = found.unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(canonical(&found), canonical(&quads), "{name}");
            assert_eq!(declared, prefixes, "{name}");
            turtle_11 += 1;
        } else if let Ok((quads, prefixes)) = as_turtle {
            let (found, declared) = found.unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(canonical(&found), canonical(&quads), "{name}");
            assert_eq!(declared, prefixes, "{name}");
            turtle_12 += 1;
        } else if found.is_ok() {
            // N3 that Turtle leaves out: `@keywords`, `@forSome`, `:x` without
            // a declared prefix.
            assert!(
                name.starts_with("turtle-syntax-bad-n3-extras-")
                    || name.starts_with("turtle-syntax-bad-prefix-0"),
                "{name}"
            );
            only_n3 += 1;
        }
    }
    assert!(
        turtle_11 > 200 && turtle_12 > 50 && only_n3 == 7,
        "{turtle_11} {turtle_12} {only_n3}"
    );
}

#[test]
fn terms_go_where_rdflib_allows_them() {
    for (text, position) in [
        (
            "\"a\" <urn:p> <urn:o> .",
            "literals are not allowed in regular RDF subjects",
        ),
        (
            "<urn:s> \"p\" <urn:o> .",
            "literals are not allowed in regular RDF predicates",
        ),
        (
            "<urn:s> _:p <urn:o> .",
            "blank nodes are not allowed in regular RDF predicates",
        ),
    ] {
        assert_eq!(generalized(text).unwrap().len(), 1, "{text}");
        let refused = ours(RdfSyntax::N3, text, None, GraphName::DefaultGraph);
        assert_eq!(refused.unwrap_err(), position);
    }
    for (text, reason) in [
        (
            "<<( <urn:s> <urn:p> <urn:o> )>> <urn:p> <urn:o> .",
            "triple terms",
        ),
        (
            "<urn:s> <<( <urn:s> <urn:p> <urn:o> )>> <urn:o> .",
            "triple terms",
        ),
        (
            "<urn:s> <urn:p> <<( \"a\" <urn:p> <urn:o> )>> .",
            "literals",
        ),
        (
            "<urn:s> <urn:p> <<( <urn:s> _:p <urn:o> )>> .",
            "blank nodes",
        ),
        ("<urn:s> <urn:p> <<( <urn:s> <urn:p> {} )>> .", "formulas"),
    ] {
        let error = generalized(text).unwrap_err();
        assert!(error.contains(reason), "{text}: {error}");
    }
}

#[test]
fn variables_are_refused() {
    for text in [
        "?x <urn:p> <urn:o> .",
        "<urn:s> ?p <urn:o> .",
        "<urn:s> <urn:p> ?o .",
        "<urn:s> <urn:p> <<( ?x <urn:p> <urn:o> )>> .",
        "@forAll <urn:x> . <urn:x> <urn:p> <urn:o> .",
    ] {
        let error = generalized(text).unwrap_err();
        assert!(error.starts_with("N3 variables"), "{text}: {error}");
    }
}

/// RDFLib replaces such a name only in the formula that declares it.
#[test]
fn a_for_some_name_is_a_blank_node_where_it_is_declared() {
    let x = Term::from(NamedNode::new_unchecked("urn:x"));
    let quads = generalized(
        "@forSome <urn:x> . <urn:x> <urn:p> <urn:x>, <<( <urn:x> <urn:p> <urn:x> )>>, _:x,
         { <urn:x> <urn:q> <<( <urn:x> <urn:p> <urn:x> )>> } .",
    )
    .unwrap();
    let node = quads[0].subject.clone();
    assert!(node.is_blank_node());
    assert_eq!(quads[0].object, node);
    let nested = quads[1].object.to_string();
    assert_eq!(nested, format!("<<( {node} <urn:p> {node} )>>"));
    assert_ne!(quads[2].object, node);
    let inner = quads
        .iter()
        .find(|quad| quad.predicate != quads[0].predicate);
    let inner = inner.unwrap();
    assert_eq!(inner.subject, x);
    assert_eq!(inner.object.to_string(), "<<( <urn:x> <urn:p> <urn:x> )>>");
}

#[test]
fn keywords_change_what_a_bare_word_is() {
    let quads = generalized("@keywords a, is, of . @prefix : <urn:x:> . s a T . o is p of s .");
    let quads = quads.unwrap();
    assert_eq!(quads[0].subject.to_string(), "<urn:x:s>");
    let inverse = [&quads[1].subject, &quads[1].predicate, &quads[1].object];
    assert_eq!(
        inverse.map(ToString::to_string),
        ["<urn:x:s>", "<urn:x:p>", "<urn:x:o>"]
    );
}

#[test]
fn literals_keep_the_identity_of_rdflib() {
    let quads = generalized(
        "<urn:s> <urn:p> \"a\", \"a\"^^<http://www.w3.org/2001/XMLSchema#string>, 1e3, 01, \
         true, \"b\"@EN-gb, \"c\"@AR--rtl .",
    )
    .unwrap();
    let objects: Vec<_> = quads.iter().map(|quad| quad.object.to_string()).collect();
    assert_eq!(objects.len(), 7);
    let Term::Literal(plain) = &quads[0].object else {
        panic!("{objects:?}")
    };
    let Term::Literal(typed) = &quads[1].object else {
        panic!("{objects:?}")
    };
    assert!(!plain.has_explicit_datatype() && typed.has_explicit_datatype());
    assert_eq!(
        objects[2],
        "\"1e3\"^^<http://www.w3.org/2001/XMLSchema#double>"
    );
    assert_eq!(
        objects[3],
        "\"01\"^^<http://www.w3.org/2001/XMLSchema#integer>"
    );
    assert_eq!(objects[5..], ["\"b\"@en-gb", "\"c\"@ar--rtl"]);
}

#[test]
fn nesting_uses_no_stack_and_triple_terms_have_a_limit() {
    for (open, close) in [("(", ")"), ("[ <urn:p> ", "]"), ("{ <urn:s> <urn:p> ", "}")] {
        let depth = 20_000;
        let text = format!(
            "<urn:s> <urn:p> {}<urn:o>{} .",
            open.repeat(depth),
            close.repeat(depth)
        );
        assert!(generalized(&text).unwrap().len() > depth, "{open}");
    }
    for (depth, accepted) in [(32, true), (33, false), (127, false)] {
        let text = format!(
            "<urn:s> <urn:p> {}<urn:o>{} .",
            "<<( <urn:s> <urn:p> ".repeat(depth),
            " )>>".repeat(depth)
        );
        let mut limit = None;
        let parsed = DocumentParser::new(RdfSyntax::N3).parse(&text, |_| Ok::<_, ParseError>(()));
        if let Err(ParseError::TripleTermNesting { limit: found }) = parsed {
            limit = Some(found);
        }
        assert_eq!(limit, (!accepted).then_some(32), "{depth}");
    }
}

#[test]
fn labelled_nodes_keep_their_label_unless_they_are_renamed() {
    let text = "_:x <urn:p> [ <urn:p> _:x ] .";
    let (quads, _) = ours(RdfSyntax::N3, text, None, GraphName::DefaultGraph).unwrap();
    let x = BlankNode::new_unchecked("x");
    assert!(quads.iter().any(|quad| quad.subject == x.clone().into()));
    assert!(quads.iter().any(|quad| quad.subject != x.clone().into()));
    let renamed = generalized(text).unwrap();
    assert!(renamed.iter().all(|quad| quad.subject != x.clone().into()));
}

/// For validation, which needs the facts.
#[test]
fn a_reader_of_facts_gets_a_blank_node_for_a_formula() {
    let mut lines = Vec::new();
    DocumentParser::new(RdfSyntax::N3)
        .without_formula_statements()
        .parse(
            "<urn:s> <urn:p> { ?x <urn:q> _:y . \"a\" <urn:q> {} } . { } => <urn:o> .",
            |quad| {
                assert!(quad.graph_name.is_default_graph());
                lines.push((quad.subject.is_blank_node(), quad.object.is_blank_node()));
                Ok::<_, ParseError>(())
            },
        )
        .unwrap();
    assert_eq!(lines, [(false, true), (true, false)]);
}
