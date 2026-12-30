use oxigraph::model::{
    BaseDirection, BlankNode, GeneralizedQuad, GraphName, Literal, NamedNode, Term, Triple,
};
use oxigraph::store::Store;
use rdf_structural_model::MAX_TRIPLE_TERM_DEPTH;

use super::super::shacl_read::CommittedGraph;
use super::*;

fn node(name: &str) -> NamedNode {
    NamedNode::new_unchecked(name)
}

fn written(store: &Store) -> Vec<u8> {
    write(&CommittedGraph(store.read_snapshot()), "current").unwrap()
}

fn rows(store: &Store) -> Vec<String> {
    let mut rows: Vec<_> = store
        .generalized_quads_for_pattern(None, None, None, None)
        .map(|quad| format!("{:?}", quad.unwrap()))
        .collect();
    rows.sort();
    rows
}

fn graphs(store: &Store) -> Vec<String> {
    let mut graphs: Vec<_> = store
        .named_graphs()
        .map(|graph| graph.unwrap().to_string())
        .collect();
    graphs.sort();
    graphs
}

/// A store with every kind of term, and each graph name in its places.
fn sample() -> Store {
    let blank = BlankNode::new("mine").unwrap();
    let nested = Triple::new(blank.clone(), node("urn:p"), node("#relative"));
    let objects: [Term; 9] = [
        node("").into(),
        blank.clone().into(),
        Literal::new_simple_literal("é\n").into(),
        Literal::new_typed_literal("é\n", node("http://www.w3.org/2001/XMLSchema#string")).into(),
        Literal::new_typed_literal("01", node("http://www.w3.org/2001/XMLSchema#integer")).into(),
        Literal::new_language_tagged_literal("x", "en-GB")
            .unwrap()
            .into(),
        Literal::new_directional_language_tagged_literal("x", "ar", BaseDirection::Rtl)
            .unwrap()
            .into(),
        Literal::new_directional_language_tagged_literal("x", "ar", BaseDirection::Ltr)
            .unwrap()
            .into(),
        Triple::new(node("urn:s"), node("urn:p"), Term::from(nested)).into(),
    ];
    let store = Store::new().unwrap();
    let mut output = store.start_transaction().unwrap();
    for graph in [
        GraphName::DefaultGraph,
        node("urn:g").into(),
        blank.clone().into(),
    ] {
        for object in &objects {
            output.insert_generalized(&GeneralizedQuad::new(
                node("urn:s"),
                node("urn:p"),
                object.clone(),
                graph.clone(),
            ));
        }
        output.insert_generalized(&GeneralizedQuad::new(
            Literal::new_simple_literal("subject"),
            blank.clone(),
            node("urn:o"),
            graph,
        ));
    }
    output.insert_named_graph(&node("urn:empty"));
    output.commit().unwrap();
    store
}

#[test]
fn every_term_and_graph_comes_back() {
    let store = sample();
    let (found, conformance) = read(&written(&store)).unwrap();
    assert_eq!(conformance, "current");
    assert_eq!(rows(&found), rows(&store));
    assert_eq!(rows(&found).len(), 30);
    assert_eq!(graphs(&found), graphs(&store));
    assert_eq!(graphs(&found).len(), 3);
    let (empty, _) = read(&written(&Store::new().unwrap())).unwrap();
    assert!(empty.is_empty().unwrap());
}

#[test]
fn equal_literals_keep_the_capitals_of_their_language_tags() {
    let store = Store::new().unwrap();
    let mut output = store.start_transaction().unwrap();
    for (number, tag) in ["en-us", "en-US", "EN-us"].into_iter().enumerate() {
        let plain: Term = Literal::new_language_tagged_literal("x", tag)
            .unwrap()
            .into();
        let directed: Term =
            Literal::new_directional_language_tagged_literal("x", tag, BaseDirection::Ltr)
                .unwrap()
                .into();
        let inner: Term = Triple::new(node("urn:s"), node("urn:p"), plain.clone()).into();
        let outer: Term = Triple::new(node("urn:s"), node("urn:p"), inner.clone()).into();
        for object in [plain, directed, inner, outer] {
            output.insert_generalized(&GeneralizedQuad::new(
                node(&format!("urn:{number}")),
                node("urn:p"),
                object,
                GraphName::DefaultGraph,
            ));
        }
    }
    output.commit().unwrap();
    // Rows are compared by `Debug`, which shows the tags as they are.
    let expected = rows(&store);
    let with_capitals = |row: &&String| row.contains("EN-us");
    assert_eq!(expected.iter().filter(with_capitals).count(), 4);
    assert_eq!(rows(&read(&written(&store)).unwrap().0), expected);
}

#[test]
fn more_terms_than_a_byte_can_number_come_back() {
    let store = Store::new().unwrap();
    let mut output = store.start_transaction().unwrap();
    for number in 0..500 {
        for predicate in ["urn:p", "urn:q"] {
            output.insert_generalized(&GeneralizedQuad::new(
                node(&format!("urn:{number}")),
                node(predicate),
                Literal::new_simple_literal("long ".repeat(number)),
                GraphName::DefaultGraph,
            ));
        }
    }
    output.commit().unwrap();
    assert_eq!(rows(&read(&written(&store)).unwrap().0), rows(&store));
}

#[test]
fn a_cut_or_changed_pickle_is_an_error() {
    let bytes = written(&sample());
    for end in 0..bytes.len() {
        assert!(read(&bytes[..end]).is_err(), "cut at {end}");
    }
    for place in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[place] ^= 1;
        assert!(read(&changed).is_err(), "changed at {place}");
    }
}

#[test]
fn another_format_names_both_numbers_and_a_way_out() {
    let mut bytes = written(&sample());
    bytes[MARK.len()] = 7;
    let message = read(&bytes).err().unwrap().to_string();
    for part in ["format 7", "format 1", "N-Quads"] {
        assert!(message.contains(part), "{message}");
    }
}

/// A pickle with a right hash: the parts after the profile come from `fill`.
fn made(fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::default();
    writer.bytes.extend(MARK);
    writer.bytes.extend(FORMAT.to_le_bytes());
    writer.text("current");
    fill(&mut writer);
    let hash = blake3::hash(&writer.bytes);
    writer.bytes.extend(hash.as_bytes());
    writer.bytes
}

/// One statement in which `fill` writes the object and the graph.
fn statement(fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
    made(|writer| {
        writer.bytes.extend(0_u64.to_le_bytes());
        writer.bytes.extend(1_u64.to_le_bytes());
        writer.term(node("urn:s").into());
        writer.term(node("urn:p").into());
        fill(writer);
    })
}

#[test]
fn a_statement_that_is_made_by_hand_is_read() {
    let bytes = statement(|writer| {
        writer.number(KNOWN);
        writer.number(DEFAULT_GRAPH);
    });
    assert_eq!(read(&bytes).unwrap().0.len().unwrap(), 1);
}

type Fill = fn(&mut Writer);

#[test]
fn wrong_contents_with_a_right_hash_are_an_error() {
    // bounded: one entry for each way in which the contents can be wrong.
    let cases: [(&str, Fill); 14] = [
        ("unknown term", |w| w.number(KNOWN + 2)),
        ("huge number", |w| w.bytes.extend([0xFF; 9])),
        ("number beyond 64 bits", |w| {
            w.bytes.extend([0xFF; 9]);
            w.bytes.push(2);
        }),
        ("object is the default graph", |w| w.number(DEFAULT_GRAPH)),
        ("text beyond the end", |w| {
            w.number(IRI);
            w.number(1 << 40);
        }),
        ("no UTF-8", |w| w.bytes.extend([0, 1, 0xFF])),
        ("language", |w| {
            w.tagged(LANGUAGE, "x");
            w.text("not a tag");
        }),
        ("language with direction", |w| {
            w.tagged(RIGHT_TO_LEFT, "x");
            w.text("not a tag");
        }),
        ("datatype is a literal", |w| {
            w.tagged(TYPED, "x");
            w.tagged(PLAIN, "y");
        }),
        ("known term in a triple term", |w| {
            w.number(TRIPLE);
            w.number(KNOWN);
        }),
        ("literal as subject of a triple term", |w| {
            w.number(TRIPLE);
            w.tagged(PLAIN, "x");
        }),
        ("blank predicate of a triple term", |w| {
            w.number(TRIPLE);
            w.tagged(BLANK, "x");
            w.tagged(BLANK, "x");
        }),
        ("literal as graph name", |w| {
            w.tagged(IRI, "urn:o");
            w.tagged(PLAIN, "x");
        }),
        ("something after the end", |w| {
            w.tagged(IRI, "urn:o");
            w.number(DEFAULT_GRAPH);
            w.number(DEFAULT_GRAPH);
        }),
    ];
    for (name, fill) in cases {
        assert!(read(&statement(fill)).is_err(), "{name}");
    }
    let literal_graph = made(|writer| {
        writer.bytes.extend(1_u64.to_le_bytes());
        writer.tagged(PLAIN, "x");
    });
    assert!(read(&literal_graph).is_err());
    assert!(read(&made(|_| ())).is_err());
    // The hash is right, but there is no room for a format number.
    let mut short = MARK.to_vec();
    short.extend(FORMAT.to_le_bytes());
    short.truncate(MARK.len() + 2);
    assert!(read(&short).is_err());
}

#[test]
fn triple_terms_nest_as_deep_as_anywhere_else() {
    let nested = |levels: usize| {
        statement(move |writer| {
            for _ in 0..levels {
                writer.number(TRIPLE);
                writer.tagged(IRI, "urn:s");
                writer.tagged(IRI, "urn:p");
            }
            writer.tagged(IRI, "urn:o");
            writer.number(DEFAULT_GRAPH);
        })
    };
    let limit = MAX_TRIPLE_TERM_DEPTH.get();
    assert!(read(&nested(limit)).is_ok());
    assert!(matches!(
        read(&nested(limit + 1)),
        Err(crate::Error::Nesting(_))
    ));
}
