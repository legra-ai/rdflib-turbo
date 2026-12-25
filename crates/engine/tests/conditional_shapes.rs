//! Execution contracts for SHACL Core 1.2 WD 2026-11-26, section 3.1.7.

use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{
    CompiledShapes, Error, GraphRead, IndexedShapesSource, Options, Result, parse_graph,
};

const PREFIX: &str = "@prefix sh:<http://www.w3.org/ns/shacl#>. @prefix rdfs:<http://www.w3.org/2000/01/rdf-schema#>.";

fn source(text: &str) -> IndexedShapesSource {
    IndexedShapesSource::parse_graph(&format!("{PREFIX}{text}"), RdfSyntax::Turtle, None).unwrap()
}

fn validate(shapes: &str, data: &str) -> pyshacl_turbo_engine::ValidationReport {
    let program = CompiledShapes::compile_conditional_shapes(source(shapes), false).unwrap();
    let data = parse_graph(data, RdfSyntax::Turtle, None).unwrap();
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

#[test]
fn condition_severity_uses_the_callers_conformance_policy() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition [sh:severity sh:Warning; sh:nodeKind sh:Literal]; sh:class <urn:Never>.";
    let program = CompiledShapes::compile_conditional_shapes(source(shapes), false).unwrap();
    for allow_warnings in [false, true] {
        let report = program
            .validate_readonly(
                &Dataset::new(),
                Options {
                    allow_warnings,
                    ..Options::default()
                },
            )
            .unwrap();
        assert_eq!(report.conforms, !allow_warnings);
    }
}

struct FailedReads;

impl GraphRead for FailedReads {
    fn selected_focus_source(&self) -> Option<&dyn pyshacl_turbo_engine::SelectedFocusSource> {
        None
    }
    fn selected_value_source(&self) -> Option<&dyn pyshacl_turbo_engine::SelectedValueSource> {
        None
    }
    fn boolean_object_state(
        &self,
        _: &GeneralizedQuad,
    ) -> Result<Option<pyshacl_turbo_engine::BuiltinBooleanState>> {
        Ok(None)
    }
    fn matching_quads<'a>(
        &'a self,
        _: Option<TermRef<'_>>,
        _: Option<TermRef<'_>>,
        _: Option<TermRef<'_>>,
        _: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a> {
        std::iter::once(Err(Error::Runtime("condition storage failure".into())))
    }
    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        std::iter::empty()
    }
    fn contains_named_graph(&self, _: &NamedOrBlankNode) -> Result<bool> {
        Ok(false)
    }
}

#[test]
fn false_conditions_do_not_hide_a_failure_in_another_condition() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:condition <urn:A>, <urn:Z>; sh:nodeKind sh:IRI. <urn:A> sh:nodeKind sh:Literal. <urn:Z> sh:class <urn:Required>.";
    let program = CompiledShapes::compile_conditional_shapes(source(shapes), false).unwrap();
    assert!(
        matches!(program.validate_readonly(&FailedReads, Options::default()), Err(Error::Runtime(message)) if message == "condition storage failure")
    );
}

#[test]
fn a_false_property_condition_is_checked_before_its_path_is_read() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:property [sh:condition [sh:nodeKind sh:Literal]; sh:path <urn:unreadable>; sh:minCount 1].";
    let program = CompiledShapes::compile_conditional_shapes(source(shapes), false).unwrap();
    assert!(
        program
            .validate_readonly(&FailedReads, Options::default())
            .unwrap()
            .conforms
    );
}

#[test]
fn advanced_filter_shapes_are_discovered_before_conditions_are_compiled() {
    let text = "<urn:S> sh:targetNode <urn:x>; sh:rule [a sh:TripleRule; sh:subject sh:this; sh:predicate <urn:p>; sh:object [sh:nodes sh:this; sh:filterShape [sh:nodeKind sh:IRI]]].";
    CompiledShapes::compile_conditional_shapes(source(text), true).unwrap();
}

#[test]
fn core_conditions_are_shapes_even_when_annotated_with_rdf_list_properties() {
    let text = "@prefix rdf:<http://www.w3.org/1999/02/22-rdf-syntax-ns#>. <urn:S> sh:targetNode <urn:x>; sh:condition <urn:C>; sh:class <urn:Never>. <urn:C> sh:nodeKind sh:Literal; rdf:first 'annotation'.";
    let program = CompiledShapes::compile_conditional_shapes(source(text), true).unwrap();
    assert!(
        program
            .validate_readonly(&Dataset::new(), Options::default())
            .unwrap()
            .conforms
    );
}

#[test]
fn conditional_class_inheritance_recognizes_the_shape_class_shortcut() {
    for (child_type, parent_type) in [
        ("sh:ShapeClass", "sh:ShapeClass"),
        ("sh:ShapeClass", "sh:NodeShape, rdfs:Class"),
        ("sh:NodeShape, rdfs:Class", "sh:ShapeClass"),
        ("<urn:Meta>", "<urn:Meta>"),
    ] {
        let shapes = format!(
            "<urn:S> sh:targetNode <urn:x>; sh:condition <urn:C>; sh:class <urn:Never>. <urn:C> a {child_type}; rdfs:subClassOf <urn:Parent>; sh:nodeKind sh:IRI. <urn:Parent> a {parent_type}; sh:nodeKind sh:Literal. <urn:Meta> rdfs:subClassOf sh:ShapeClass."
        );
        assert!(
            validate(&shapes, "").conforms,
            "{child_type} -> {parent_type}"
        );
    }
}
