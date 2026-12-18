use oxigraph::io::RdfFormat;

use super::*;

fn messages(shape: &str) -> Vec<String> {
    let prefixes = "@prefix sh:<http://www.w3.org/ns/shacl#>. @prefix xsd:<http://www.w3.org/2001/XMLSchema#>. @prefix rdf:<http://www.w3.org/1999/02/22-rdf-syntax-ns#>.";
    let shapes = crate::IndexedShapesSource::parse_graph(
        &format!(
            "{prefixes} <urn:A> sh:datatype xsd:string. <urn:B> sh:class <urn:K>. <urn:S> a sh:NodeShape; sh:targetNode <urn:a>; {shape}."
        ),
        RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let mut data = parse(
        "<urn:a> <urn:p> 1, <urn:o>; <urn:r> <urn:o>; <urn:s> <urn:z>.",
        RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let report = CompiledShapes::compile(shapes, true)
        .unwrap()
        .validate(&mut data, Options::default())
        .unwrap();
    let mut lines: Vec<_> = report
        .text
        .lines()
        .filter_map(|line| line.strip_prefix("\tMessage: "))
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

#[test]
fn components_without_a_native_message_use_pyshacl_wording() {
    // Expected text is pySHACL 0.40.2's generic message for each component.
    for (shape, expected) in [
        (
            "sh:or (<urn:A> <urn:B>)",
            "Node <urn:a> must conform to one or more shapes in <urn:A> , <urn:B>",
        ),
        (
            "sh:and (<urn:A> <urn:B>)",
            "Node <urn:a> must conform to all shapes in <urn:A> , <urn:B>",
        ),
        (
            "sh:xone (<urn:A> <urn:B>)",
            "Node <urn:a> must conform to exactly one shape in <urn:A> , <urn:B>",
        ),
        (
            "sh:not [sh:nodeKind sh:IRI]",
            "Node <urn:a> must not conform to shape [ sh:nodeKind sh:IRI ]",
        ),
        (
            "sh:closed true; sh:ignoredProperties (<urn:p> <urn:r>)",
            "Node <urn:a> is closed. It cannot have value: <urn:z>",
        ),
        (
            "sh:hasValue <urn:zz>",
            "Node <urn:a> value is not a in the set of values: ['<urn:zz>']",
        ),
        (
            "sh:in (<urn:x> 2)",
            "Value <urn:a> not in list ['<urn:x>', 'Literal(\"2\", datatype=xsd:integer)']",
        ),
    ] {
        assert_eq!(messages(shape), vec![expected.to_owned()], "{shape}");
    }
    assert_eq!(
        messages("sh:equals <urn:s>"),
        [
            "Value of <urn:a>-><urn:s> != <urn:a>",
            "Value of <urn:a>-><urn:s> != <urn:z>"
        ]
    );
}

#[test]
fn property_messages_name_the_value_and_path() {
    assert_eq!(
        messages("sh:property [sh:path <urn:p>; sh:hasValue <urn:zz>]"),
        vec!["Node <urn:a>-><urn:p> does not contain a value in the set: ['<urn:zz>']".to_owned()]
    );
    assert_eq!(
        messages("sh:property [sh:path <urn:p>; sh:disjoint <urn:r>]"),
        vec!["Value of <urn:a>-><urn:r> == <urn:o>".to_owned()]
    );
    assert_eq!(
        messages("sh:property [sh:path <urn:p>; sh:not [sh:nodeKind sh:IRI]]"),
        ["Node <urn:o> must not conform to shape [ sh:nodeKind sh:IRI ]"]
    );
}

#[test]
fn malformed_membership_lists_print_rdflib_items() {
    // RDFLib's Graph.items stops at a literal or rest-less head, so pySHACL
    // prints the members it reached.
    assert_eq!(
        messages("sh:in \"not-list\""),
        ["Value <urn:a> not in list []"]
    );
    assert_eq!(
        messages("sh:in [rdf:first <urn:x>]"),
        ["Value <urn:a> not in list ['<urn:x>']"]
    );
}
