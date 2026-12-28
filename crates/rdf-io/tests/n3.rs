//! N3, compared with Oxigraph where both read the same language.

mod oxigraph;

use oxrdf::dataset::CanonicalizationAlgorithm;
use oxrdf::{BlankNode, Dataset, GeneralizedQuad, GraphName, Quad, Term};
use turbo_rdf_io::{DocumentParser, N3Term, ParseError, RdfSyntax};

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
            if found
                .as_ref()
                .is_err_and(|error| error.contains("need a Graph"))
            {
                // The file is no Turtle: it has a formula, which has its own reader.
                assert!(as_turtle.is_err(), "{name}");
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

/// The statements with their formulas, one line each, and the number of formulas.
fn formulas(text: &str) -> Result<(Vec<String>, u64), String> {
    let shown = |term: N3Term<'_>| match term {
        N3Term::Rdf(term) => term.to_string(),
        N3Term::Formula(number) => format!("{{{number}}}"),
        N3Term::Variable(name) => format!("?{name}"),
        other => panic!("{other:?}"),
    };
    let mut lines = Vec::new();
    DocumentParser::new(RdfSyntax::N3)
        .with_base_iri(Some("urn:base"))
        .parse_formulas(text, |statement| {
            lines.push(format!(
                "{} | {} {} {}",
                statement.formula,
                shown(statement.subject),
                shown(statement.predicate),
                shown(statement.object)
            ));
            Ok::<_, ParseError>(())
        })
        .map(|(_, count)| (lines, count))
        .map_err(|error| error.to_string())
}

#[test]
fn formulas_and_variables_have_their_own_reader() {
    for text in [
        "<urn:s> <urn:p> {} .",
        "<urn:kept> <urn:p> <urn:o> . { <urn:s> <urn:p> <urn:o> } <urn:p> <urn:o> .",
        "?x <urn:p> <urn:o> .",
        "<urn:s> ?p <urn:o> .",
        "<urn:s> <urn:p> ?o .",
        "@forAll <urn:x> . <urn:x> <urn:p> <urn:o> .",
    ] {
        let parsed =
            DocumentParser::new(RdfSyntax::N3).parse_generalized(text, |_| Ok::<_, ParseError>(()));
        assert!(matches!(parsed, Err(ParseError::Formula)), "{text}");
    }
    assert_eq!(
        formulas("{ ?x <urn:p> { ?x <urn:q> 1 } } => { } ."),
        Ok((
            vec![
                "2 | ?x <urn:q> \"1\"^^<http://www.w3.org/2001/XMLSchema#integer>".into(),
                "1 | ?x <urn:p> {2}".into(),
                "0 | {1} <http://www.w3.org/2000/10/swap/log#implies> {3}".into(),
            ],
            3
        ))
    );
    // RDFLib's reading of `<=`.
    assert_eq!(
        formulas("<urn:a> <= <urn:b> .").unwrap().0,
        ["0 | <urn:b> <http://www.w3.org/2000/10/swap/log#implies> <urn:a>"]
    );
    // A name of `@forAll` holds in nested formulas too.
    assert_eq!(
        formulas("@forAll <urn:x#y>, <urn:z> . <urn:x#y> <urn:p> { <urn:z> <urn:p> <urn:x#y> } .")
            .unwrap()
            .0,
        ["1 | ?urn:z <urn:p> ?y", "0 | ?y <urn:p> {1}"]
    );
    for text in [
        "<urn:s> <urn:p> <<( ?x <urn:p> <urn:o> )>> .",
        "{ <urn:s> <urn:p> } .",
    ] {
        assert!(formulas(text).is_err(), "{text}");
    }
}

#[test]
fn a_blank_node_label_counts_in_one_formula() {
    let (lines, _) =
        formulas("_:x <urn:p> { _:x <urn:q> _:x . _:x <urn:r> { _:x <urn:s> _:y } } .").unwrap();
    let subjects: Vec<_> = lines
        .iter()
        .map(|line| line.split(' ').nth(2).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[3].starts_with("0 | _:x "), "{lines:?}");
    let (inner, middle): (Vec<_>, Vec<_>) =
        lines[..3].iter().partition(|line| line.starts_with("2 |"));
    assert_eq!((inner.len(), middle.len()), (1, 2));
    let mut distinct = subjects.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 3, "{lines:?}");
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
    let variable = DocumentParser::new(RdfSyntax::N3)
        .without_formula_statements()
        .parse("?x <urn:q> <urn:o> .", |_| Ok::<_, ParseError>(()));
    assert!(matches!(variable, Err(ParseError::Formula)));
}

/// RDFLib replaces such a name only in the formula that declares it.
#[test]
fn a_for_some_name_is_a_blank_node_where_it_is_declared() {
    let quads = generalized(
        "@forSome <urn:x> . <urn:x> <urn:p> <urn:x>, <<( <urn:x> <urn:p> <urn:x> )>>, _:x .",
    )
    .unwrap();
    let node = quads[0].subject.clone();
    assert!(node.is_blank_node());
    assert_eq!(quads[0].object, node);
    let nested = quads[1].object.to_string();
    assert_eq!(nested, format!("<<( {node} <urn:p> {node} )>>"));
    assert_ne!(quads[2].object, node);
    let (lines, _) = formulas(
        "@forSome <urn:x> . <urn:s> <urn:p>
         { <urn:x> <urn:q> <<( <urn:x> <urn:p> <urn:x> )>> } .",
    )
    .unwrap();
    assert_eq!(
        lines[0],
        "1 | <urn:x> <urn:q> <<( <urn:x> <urn:p> <urn:x> )>>"
    );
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
    assert_eq!(objects[5..], ["\"b\"@EN-gb", "\"c\"@AR--rtl"]);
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
        assert!(formulas(&text).unwrap().0.len() > depth, "{open}");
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
