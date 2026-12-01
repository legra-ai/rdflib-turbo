//! Execution contracts for SHACL Core 1.2 WD 2026-11-26, section 3.1.7.

use pyshacl_turbo_engine::oxigraph::{io::RdfFormat, model::*};
use pyshacl_turbo_engine::{CompiledShapes, IndexedShapesSource, Options, parse_graph};

const PREFIX: &str = "@prefix sh:<http://www.w3.org/ns/shacl#>. @prefix rdfs:<http://www.w3.org/2000/01/rdf-schema#>.";

fn source(text: &str) -> IndexedShapesSource {
    IndexedShapesSource::parse_graph(&format!("{PREFIX}{text}"), RdfFormat::Turtle, None).unwrap()
}

fn validate(shapes: &str, data: &str) -> pyshacl_turbo_engine::ValidationReport {
    let program = CompiledShapes::compile_conditional_shapes(source(shapes), false).unwrap();
    let data = parse_graph(data, RdfFormat::Turtle, None).unwrap();
    program
        .validate_readonly(&data, Options::default())
        .unwrap()
}

#[test]
fn false_conditions_suppress_only_the_conditional_shapes_results() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition [sh:property [sh:path <urn:kind>; sh:hasValue 'chosen']]; sh:property [sh:path <urn:required>; sh:minCount 1].";
    assert!(validate(shapes, "<urn:x> <urn:kind> 'other'.").conforms);
    let report = validate(shapes, "<urn:x> <urn:kind> 'chosen'.");
    assert!(!report.conforms);
    assert_eq!(
        report
            .graph
            .quads_for_pattern(
                None,
                Some(NamedNodeRef::new_unchecked(
                    "http://www.w3.org/ns/shacl#sourceConstraintComponent"
                )),
                None,
                None
            )
            .count(),
        1
    );
    assert!(report.text.contains("MinCountConstraintComponent"));
    assert!(!report.text.contains("HasValueConstraintComponent"));
}

#[test]
fn property_conditions_apply_to_the_focus_not_the_path_values() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:property [sh:path <urn:p>; sh:condition [sh:nodeKind sh:IRI]; sh:datatype <http://www.w3.org/2001/XMLSchema#integer>].";
    assert!(!validate(shapes, "<urn:x> <urn:p> 'not an integer'.").conforms);
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:property [sh:path <urn:p>; sh:condition [sh:nodeKind sh:Literal]; sh:datatype <http://www.w3.org/2001/XMLSchema#integer>].";
    assert!(validate(shapes, "<urn:x> <urn:p> 'not an integer'.").conforms);
}

#[test]
fn shape_expecting_constraints_respect_conditions_without_leaking_probe_reports() {
    for constraint in ["sh:node <urn:C>", "sh:and (<urn:C>)"] {
        let shapes = format!(
            "<urn:S> sh:targetNode <urn:x>; {constraint}. <urn:C> sh:condition [sh:nodeKind sh:Literal]; sh:class <urn:Never>."
        );
        assert!(validate(&shapes, "").conforms);
    }
}

#[test]
fn every_condition_must_conform_and_deactivated_conditions_have_no_effect() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition [sh:nodeKind sh:IRI], [sh:nodeKind sh:Literal]; sh:class <urn:Never>.";
    assert!(validate(shapes, "").conforms);
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition [sh:deactivated true; sh:nodeKind sh:Literal]; sh:class <urn:Never>.";
    assert!(!validate(shapes, "").conforms);
}

#[test]
fn class_conditions_include_transitive_node_shape_superclasses() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition <urn:C>; sh:class <urn:Never>. <urn:C> a sh:NodeShape, rdfs:Class; rdfs:subClassOf <urn:Middle>; sh:nodeKind sh:IRI. <urn:Middle> rdfs:subClassOf <urn:Parent>. <urn:Parent> a sh:NodeShape, rdfs:Class; sh:nodeKind sh:Literal.";
    assert!(validate(shapes, "").conforms);
}

#[test]
fn recursive_conditions_fail_instead_of_silently_skipping_recursion() {
    let shapes =
        "<urn:S> sh:targetNode <urn:x>; sh:condition <urn:C>. <urn:C> sh:condition <urn:S>.";
    let program = CompiledShapes::compile_conditional_shapes(source(shapes), false).unwrap();
    let data = Dataset::new();
    assert!(
        program
            .validate_readonly(&data, Options::default())
            .is_err()
    );
}

#[test]
fn default_pyshacl_compilation_keeps_conditions_as_annotations() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition [sh:nodeKind sh:Literal]; sh:class <urn:Never>.";
    for advanced in [false, true] {
        let program = CompiledShapes::compile(source(shapes), advanced).unwrap();
        let report = program
            .validate_readonly(&Dataset::new(), Options::default())
            .unwrap();
        assert!(!report.conforms);
    }
}
