use super::*;
use crate::{CompiledShapes, IndexedShapesSource, Options, parse_graph};
use oxigraph::io::RdfFormat;

const PREFIX: &str = "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <urn:x:> . ";
const NAMES: [&str; 6] = ["b", "f", "a", "e", "c", "d"];

fn order(rows: &[(&str, &str, &str)]) -> LogicalOrder {
    let mut builder = LogicalOrderBuilder::default();
    for (shape, parameter, value) in rows {
        let predicate = NamedNode::new_unchecked(format!("{SH}{parameter}"));
        builder.observe(
            NamedNodeRef::new_unchecked(shape).into(),
            predicate.as_ref().into(),
            NamedNodeRef::new_unchecked(value).into(),
        );
    }
    builder.finish()
}

/// The first message of a shape whose parameter repeats once per name.
fn message(parameter: &str, names: &[&str]) -> String {
    let value = |name: &&str| match parameter {
        "not" => format!("ex:{name}"),
        _ => format!("( ex:{name} ex:{name} )"),
    };
    // sh:not fails when the value conforms; the lists fail when it does not.
    let kind = if parameter == "not" { "IRI" } else { "Literal" };
    let declarations: String = NAMES
        .iter()
        .map(|name| format!("ex:{name} sh:nodeKind sh:{kind} . "))
        .collect();
    let shapes = format!(
        "{PREFIX}{declarations} ex:S a sh:NodeShape ; sh:targetNode ex:n ; sh:{parameter} {} .",
        names.iter().map(value).collect::<Vec<_>>().join(" , ")
    );
    let source = IndexedShapesSource::parse_graph(&shapes, RdfFormat::Turtle, None).unwrap();
    let report = CompiledShapes::compile(source, false)
        .unwrap()
        .validate(
            &mut parse_graph("<urn:x:n> <urn:x:p> 1 .", RdfFormat::Turtle, None).unwrap(),
            Options::default(),
        )
        .unwrap();
    report
        .text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Message: ").map(str::to_owned))
        .unwrap()
}

#[test]
fn default_messages_list_repeated_values_in_source_order() {
    let mut reversed = NAMES;
    reversed.reverse();
    for names in [NAMES, reversed] {
        for (parameter, phrase) in [
            ("and", "conform to all shapes in"),
            ("or", "conform to one or more shapes in"),
            ("xone", "conform to exactly one shape in"),
        ] {
            let lists = names.map(|name| format!("(<urn:x:{name}> , <urn:x:{name}>)"));
            assert_eq!(
                message(parameter, &names),
                format!("Node <urn:x:n> must {phrase} {}", lists.join(" and "))
            );
        }
        let shapes = names.map(|name| format!("<urn:x:{name}>"));
        assert_eq!(
            message("not", &names),
            format!(
                "Node <urn:x:n> must not conform to any shapes in {}",
                shapes.join(" , ")
            )
        );
    }
}

#[test]
fn only_repeated_logical_parameters_retain_a_witness() {
    let single = order(&[
        ("urn:s", "or", "urn:1"),
        ("urn:s", "or", "urn:1"),
        ("urn:s", "and", "urn:1"),
        ("urn:s", "class", "urn:1"),
        ("urn:s", "class", "urn:2"),
    ]);
    assert_eq!(single, LogicalOrder::default());
    let mut builder = LogicalOrderBuilder::default();
    let term = NamedNodeRef::new_unchecked("urn:other").into();
    builder.observe(term, term, term);
    builder.observe(term, LiteralRef::new_simple_literal("p").into(), term);
    assert_eq!(builder.finish(), LogicalOrder::default());
}

#[test]
fn equality_follows_value_order_but_not_shape_order() {
    let first = ("urn:s", "or", "urn:1");
    let second = ("urn:s", "or", "urn:2");
    let other = [("urn:t", "not", "urn:1"), ("urn:t", "not", "urn:2")];
    let left = order(&[first, second, other[0], other[1]]);
    assert_eq!(left, order(&[other[0], first, other[1], second, first]));
    assert_ne!(left, order(&[second, first, other[0], other[1]]));
    let shape: Term = NamedNode::new_unchecked("urn:s").into();
    assert_eq!(left.get(&shape, "or").unwrap().len(), 2);
    assert!(left.get(&shape, "not").is_none());
}
