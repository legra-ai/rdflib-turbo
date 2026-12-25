//! pySHACL 0.40.2 cuts a blank-node description off after six nested frames,
//! but keeps every description it has finished for the rest of the run. An
//! inner result is described before the outer one, so its text is reused there
//! in full. The expected texts below are those of pySHACL with RDFLib 7.6.0.
use pyshacl_turbo_engine::oxigraph::io::RdfFormat;
use pyshacl_turbo_engine::{CompiledShapes, IndexedShapesSource, Options, parse_dataset};

const CUT: &str = "<http://recursion.too.deep>";
const LEAF: &str = "[ sh:nodeKind sh:Literal ]";

/// `inner` inside `depth` blank nodes that each refer to the next one.
fn nested(depth: usize, open: &str, inner: &str, close: &str) -> String {
    format!("{}{inner}{}", open.repeat(depth), close.repeat(depth))
}

fn nodes(depth: usize, inner: &str) -> String {
    nested(depth, "[ sh:node ", inner, " ]")
}

/// The report text for `ex:a` validated against `ex:S`.
fn report(shape: &str, data: &str) -> String {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
         ex:S a sh:NodeShape ; sh:targetNode ex:a ; {shape} ."
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfFormat::Turtle, None).unwrap();
    let data = format!("@prefix ex: <http://example.org/> . {data}");
    let mut data = parse_dataset(&data, RdfFormat::Turtle, None).unwrap();
    let options = Options {
        namespaces: vec![("ex".into(), "http://example.org/".into())],
        ..Options::default()
    };
    CompiledShapes::compile(shapes, false)
        .unwrap()
        .validate(&mut data, options)
        .unwrap()
        .text
}

fn message(shape: &str) -> String {
    format!("\tMessage: Value does not conform to Shape {shape}. See details")
}

#[test]
fn shapes_described_by_inner_results_are_printed_in_full() {
    // bounded: depths around the limit of six frames, and the deepest shape
    // that the default validation depth accepts.
    for depth in [4, 5, 6, 7, 8, 12] {
        let text = report(&format!("sh:node {}", nodes(depth, LEAF)), "");
        assert!(!text.contains(CUT), "depth {depth}: {text}");
        assert!(text.contains(&message(&nodes(depth, LEAF))), "{text}");
    }
}

#[test]
fn a_conforming_inner_shape_leaves_the_description_cut_off() {
    let leaf = "[ sh:nodeKind sh:IRI ]";
    let text = |depth| report(&format!("sh:not {}", nodes(depth, leaf)), "");
    assert!(text(5).contains(&format!("shape {}\n", nodes(5, leaf))));
    for depth in [6, 7, 8] {
        let expected = format!("shape {}\n", nodes(6, CUT));
        assert!(text(depth).contains(&expected), "{}", text(depth));
    }
}

#[test]
fn a_description_that_was_cut_off_first_stays_cut_off() {
    // The node-kind result describes the whole shape before the inner results.
    let shape = format!(
        "sh:node [ sh:nodeKind sh:Literal ; sh:node {} ]",
        nodes(7, LEAF)
    );
    let text = report(&shape, "");
    for frames in 1..=5 {
        assert!(text.contains(&message(&nodes(frames, CUT))), "{text}");
    }
    assert!(text.contains(&message(&nodes(1, LEAF))), "{text}");
}

#[test]
fn results_that_a_logical_constraint_discards_count_as_described() {
    for (name, phrase) in [
        ("or", "one or more shapes in"),
        ("and", "all shapes in"),
        ("xone", "exactly one shape in"),
    ] {
        let shape = nested(8, &format!("[ sh:{name} ( "), LEAF, " ) ]");
        let text = report(&format!("sh:{name} ( {shape} )"), "");
        assert!(text.contains(&format!("{phrase} {shape}\n")), "{text}");
    }
}

#[test]
fn data_nodes_described_by_inner_results_are_printed_in_full() {
    let value = nested(8, "[ ex:p ", "ex:end", " ]");
    let data = format!("ex:a ex:p {value} .");
    let property = "[ sh:path ex:p ; sh:node ";
    let shape = nested(
        5,
        &format!("[ sh:property {property}"),
        "[ sh:property [ sh:path ex:p ; sh:maxCount 0 ] ]",
        " ] ]",
    );
    let text = report(&format!("sh:property {property}{shape} ]"), &data);
    assert!(text.contains(&format!("\tValue Node: {value}\n")), "{text}");

    // One result describes only the value itself, so nothing is reused.
    let text = report("sh:property [ sh:path ex:p ; sh:nodeKind sh:IRI ]", &data);
    let cut = nested(6, "[ ex:p ", CUT, " ]");
    assert!(text.contains(&format!("\tValue Node: {cut}\n")), "{text}");
}
