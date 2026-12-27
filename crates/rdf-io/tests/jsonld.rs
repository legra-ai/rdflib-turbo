//! JSON-LD, compared with Oxigraph.

mod oxigraph;

use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{
    BaseDirection, BlankNode, Dataset, GraphName, Literal, NamedNode, Quad, Term,
    vocab::{rdf, xsd},
};
use turbo_rdf_io::{DocumentWriter, RdfSyntax, WriteError};

use oxigraph::{ours, read, w3c_files};

const BASE: &str = "http://example.org/dir/file";

fn named(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

fn canonical(quads: &[Quad]) -> Dataset {
    let mut dataset: Dataset = quads.iter().collect();
    dataset.canonicalize(CanonicalizationAlgorithm::Unstable);
    dataset
}

fn objects(text: &str) -> Vec<Term> {
    let (quads, _) = ours(RdfSyntax::JsonLd, text, None, GraphName::DefaultGraph).unwrap();
    quads.into_iter().map(|quad| quad.object).collect()
}

/// Documents that Oxigraph reads against the specification, that we read as
/// RDFLib does, or whose terms without a valid IRI we ignore as RDFLib does.
const DIFFERENT: [&str; 11] = [
    "0122-in.jsonld",
    "0123-in.jsonld",
    "c015-in.jsonld",
    "c032-in.jsonld",
    "c033-in.jsonld",
    "c037-in.jsonld",
    "c038-in.jsonld",
    "er20-in.jsonld",
    "e062-in.jsonld",
    "e091-in.jsonld",
    "li12-in.jsonld",
];

#[test]
fn the_w3c_files_read_as_oxigraph_reads_them() {
    let (mut accepted, mut refused) = (0, 0);
    let mut different = Vec::new();
    for path in w3c_files(&["jsonld"]) {
        let text = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        if DIFFERENT.contains(&name) {
            continue;
        }
        let found = ours(
            RdfSyntax::JsonLd,
            &text,
            Some(BASE),
            GraphName::DefaultGraph,
        );
        let expected = read(
            RdfSyntax::JsonLd,
            &text,
            Some(BASE),
            GraphName::DefaultGraph,
        );
        match (found, expected) {
            (Ok((found, declared)), Ok((quads, prefixes))) => {
                if canonical(&found) != canonical(&quads) {
                    different.push(format!("{name} statements"));
                }
                if declared != prefixes {
                    different.push(format!("{name} {declared:?} {prefixes:?}"));
                }
                accepted += 1;
            }
            (Err(_), Err(_)) => refused += 1,
            (found, expected) => {
                different.push(format!("{name} {:?} {:?}", found.err(), expected.err()))
            }
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
    assert!(accepted > 300 && refused > 80, "{accepted} {refused}");
}

#[test]
fn a_written_string_datatype_is_kept() {
    let found = objects(
        r#"{"@context": {"t": {"@id": "urn:t", "@type": "http://www.w3.org/2001/XMLSchema#string"}},
            "@id": "urn:s", "t": "a",
            "urn:u": ["a", {"@value": "a", "@type": "http://www.w3.org/2001/XMLSchema#string"}]}"#,
    );
    let plain = Term::from(Literal::new_simple_literal("a"));
    let typed = Term::from(Literal::new_typed_literal("a", xsd::STRING));
    assert_eq!(found.len(), 3);
    assert_eq!(found.iter().filter(|object| **object == plain).count(), 1);
    assert_eq!(found.iter().filter(|object| **object == typed).count(), 2);
}

#[test]
fn numbers_and_directions_are_those_of_oxigraph() {
    let mut different = Vec::new();
    for value in [
        "1",
        "-0",
        "0.0",
        "1.0",
        "1.5",
        "1e2",
        "1e21",
        "9007199254740993",
        "true",
        "null",
        r#"{"@value": 5, "@type": "http://www.w3.org/2001/XMLSchema#double"}"#,
        r#"{"@value": 5.5, "@type": "http://www.w3.org/2001/XMLSchema#integer"}"#,
        r#"{"@value": "a", "@direction": "rtl"}"#,
        r#"{"@value": "a", "@language": "AR", "@direction": "rtl"}"#,
        r#"{"@value": {"b": 1.0, "a": [1e30, "x"]}, "@type": "@json"}"#,
        r#"{"@list": [1, {"@list": []}]}"#,
        r#"{"@set": [{"@id": "_:x"}, {"@id": "rel"}]}"#,
    ] {
        let text = format!(r#"{{"@id": "urn:s", "urn:p": {value}}}"#);
        let found = ours(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph);
        let expected = read(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph);
        let shown = |document: Result<(Vec<Quad>, _), String>| {
            document.ok().map(|(quads, _): (_, Vec<_>)| {
                let text = canonical(&quads).to_string();
                let mut lines: Vec<_> = text.lines().map(str::to_owned).collect();
                lines.sort();
                lines
            })
        };
        let (found, expected) = (shown(found), shown(expected));
        if found != expected {
            different.push(format!("{value}: {found:?} {expected:?}"));
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}

/// As in RDFLib. Oxigraph makes it a double.
#[test]
fn an_integer_of_any_size_keeps_its_digits() {
    for digits in ["12345678901234567890123", "-12345678901234567890123"] {
        let found = objects(&format!(r#"{{"@id": "urn:s", "urn:p": {digits}}}"#));
        let integer = Literal::new_typed_literal(digits, xsd::INTEGER);
        assert_eq!(found, [Term::from(integer)]);
    }
}

#[test]
fn nesting_is_bounded() {
    let nested = |depth: usize| {
        let text = format!("{}1{}", r#"{"urn:p":"#.repeat(depth), "}".repeat(depth));
        ours(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph)
    };
    assert_eq!(nested(2_048).unwrap().0.len(), 2_048);
    for depth in [2_049, 100_000] {
        assert!(nested(depth).is_err());
    }
}

#[test]
fn named_blank_nodes_keep_their_label() {
    let text = r#"{"@id": "_:x", "urn:p": [{"@id": "_:é.1"}, {"urn:q": 1}]}"#;
    let (quads, _) = ours(RdfSyntax::JsonLd, text, None, GraphName::DefaultGraph).unwrap();
    let labels: Vec<_> = quads.iter().map(|quad| quad.object.to_string()).collect();
    assert_eq!(quads[0].subject, BlankNode::new_unchecked("x").into());
    assert!(labels.contains(&"_:é.1".to_owned()), "{labels:?}");
    assert!(
        labels.iter().any(|label| label.starts_with("_:a")),
        "{labels:?}"
    );
}

#[test]
fn oxigraph_reads_what_is_written() {
    let text = " tab\t \"q\" back\\ line\n return\r \u{0} é \u{1F600} ";
    let objects: Vec<Term> = vec![
        Literal::new_simple_literal(text).into(),
        Literal::new_typed_literal("1", xsd::INTEGER).into(),
        Literal::new_language_tagged_literal_unchecked("a", "en-gb").into(),
        Literal::new_directional_language_tagged_literal_unchecked("a", "ar", BaseDirection::Rtl)
            .into(),
        Literal::new_typed_literal("{\"a\":[1,true]}", rdf::JSON).into(),
        rdf::NIL.into_owned().into(),
        named("http://example.org/é?q=1&r#f").into(),
        BlankNode::new_unchecked("x.1-é").into(),
        BlankNode::new_from_unique_id(0xa1).into(),
    ];
    let mut quads = Vec::new();
    for graph in [
        GraphName::DefaultGraph,
        named("urn:g").into(),
        BlankNode::new_unchecked("g").into(),
    ] {
        for subject in ["urn:s", "urn:t"] {
            quads.push(Quad::new(
                named(subject),
                rdf::TYPE,
                named("urn:T"),
                graph.clone(),
            ));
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
    let mut writer = DocumentWriter::new(RdfSyntax::JsonLd);
    for quad in &quads {
        writer.write(quad).unwrap();
    }
    let document = writer.finish().unwrap();
    for found in [
        read(RdfSyntax::JsonLd, &document, None, GraphName::DefaultGraph),
        ours(RdfSyntax::JsonLd, &document, None, GraphName::DefaultGraph),
    ] {
        assert_eq!(
            canonical(&found.unwrap().0),
            canonical(&quads),
            "{document}"
        );
    }
}

#[test]
fn a_triple_term_is_refused() {
    let triple = oxrdf::Triple::new(named("urn:s"), named("urn:p"), named("urn:o"));
    let quad = Quad::new(
        named("urn:s"),
        named("urn:p"),
        triple,
        GraphName::DefaultGraph,
    );
    let refused = DocumentWriter::new(RdfSyntax::JsonLd).write(&quad);
    assert!(
        matches!(refused, Err(WriteError::Unwritable(_))),
        "{refused:?}"
    );
}

#[test]
fn contexts_define_the_same_prefixes_as_in_oxigraph() {
    let document = |context: &str, name: &str| {
        format!(r#"{{"@context": {context}, "@id": "urn:s", "{name}": "1"}}"#)
    };
    for (context, name) in [
        (r#"{"x": {"@id": "urn:x#"}}"#, "x:p"),
        (r#"{"x": {"@id": "urn:x#", "@prefix": false}}"#, "x:p"),
        (r#"{"x": {"@reverse": "urn:x#"}}"#, "x:p"),
        (r##"{"x#": "urn:x#"}"##, "x#:p"),
        (r#"{"x": "urn:x#", "@vocab": "x:v/"}"#, "p"),
        (r#"[{"x": "urn:x#"}, {"@vocab": "x:v/"}]"#, "p"),
        (r#"{"@version": 1.1, "x": "urn:x#"}"#, "x:p"),
    ] {
        let text = document(context, name);
        let found = ours(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph).unwrap();
        let expected = read(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph).unwrap();
        assert_eq!(found, expected, "{context}");
    }
    for (context, name) in [
        (r#"{"a/b": "urn:x#"}"#, "a/b:p"),
        (r#"{"x": {"@id": "urn:x#", "@prefix": null}}"#, "x:p"),
        (
            r#"[{"@protected": true, "x": "urn:x#"}, {"x": "urn:y#"}]"#,
            "x:p",
        ),
        (r#"{"@version": 1.0, "x": "urn:x#"}"#, "x:p"),
    ] {
        let text = document(context, name);
        for result in [
            ours(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph)
                .map(drop)
                .is_err(),
            read(RdfSyntax::JsonLd, &text, None, GraphName::DefaultGraph)
                .map(drop)
                .is_err(),
        ] {
            assert!(result, "{context}");
        }
    }
}
