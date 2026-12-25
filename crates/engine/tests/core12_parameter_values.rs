//! SHACL Core 1.2 WD 2026-12-04 type alternatives and property-pair paths.

use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{CompiledShapes, IndexedShapesSource, Options, parse_graph};

const PREFIX: &str = "@prefix sh:<http://www.w3.org/ns/shacl#>. @prefix rdf:<http://www.w3.org/1999/02/22-rdf-syntax-ns#>. @prefix rdfs:<http://www.w3.org/2000/01/rdf-schema#>. @prefix xsd:<http://www.w3.org/2001/XMLSchema#>.";

fn compile(shapes: &str) -> pyshacl_turbo_engine::Result<CompiledShapes> {
    CompiledShapes::compile(
        IndexedShapesSource::parse_graph(&format!("{PREFIX}{shapes}"), RdfSyntax::Turtle, None)
            .unwrap(),
        false,
    )
}

fn validate(shapes: &str, data: &str) -> pyshacl_turbo_engine::ValidationReport {
    compile(shapes)
        .unwrap()
        .validate_readonly(
            &parse_graph(&format!("{PREFIX}{data}"), RdfSyntax::Turtle, None).unwrap(),
            Options::default(),
        )
        .unwrap()
}

fn result_count(report: &pyshacl_turbo_engine::ValidationReport) -> usize {
    report
        .graph
        .quads_for_pattern(
            None,
            Some(NamedNodeRef::new_unchecked(
                "http://www.w3.org/ns/shacl#sourceConstraintComponent",
            )),
            None,
            None,
        )
        .count()
}

#[test]
fn datatype_lists_are_alternatives_with_exact_datatype_and_lexical_checks() {
    let report = validate(
        "<urn:S> sh:targetNode 'ok', 'ok'@en, 1; sh:datatype (xsd:string rdf:langString).",
        "",
    );
    assert!(!report.conforms);
    assert_eq!(result_count(&report), 1);
    assert!(report.text.contains("DatatypeConstraintComponent"));
    assert!(report.text.contains("string"));
    let report = validate(
        "<urn:S> sh:targetNode 'bad'^^xsd:integer, '2'^^xsd:int, 1; sh:datatype (xsd:integer xsd:boolean).",
        "",
    );
    assert_eq!(result_count(&report), 2);
}

#[test]
fn class_lists_are_disjunctions_and_separate_parameters_remain_conjunctive() {
    let data =
        "<urn:cat> a <urn:Kitten>. <urn:Kitten> rdfs:subClassOf <urn:Cat>. <urn:dog> a <urn:Dog>.";
    let report = validate(
        "<urn:S> sh:targetNode <urn:cat>, <urn:dog>, <urn:other>, 'literal'; sh:class (<urn:Cat> <urn:Dog>).",
        data,
    );
    assert_eq!(result_count(&report), 2);
    let report = validate(
        "<urn:S> sh:targetNode <urn:cat>; sh:class (<urn:Cat> <urn:Dog>), <urn:Required>.",
        data,
    );
    assert_eq!(result_count(&report), 1);
}

#[test]
fn primitive_node_kind_lists_match_the_union_and_keep_single_composites() {
    let report = validate(
        "<urn:S> sh:targetNode <urn:iri>, 'literal', []; sh:nodeKind (sh:BlankNode sh:IRI).",
        "",
    );
    assert_eq!(result_count(&report), 1);
    assert!(report.text.contains("NodeKindConstraintComponent"));
    assert!(report.text.contains("BlankNode"));
    assert!(
        validate(
            "<urn:S> sh:targetNode <urn:iri>, 'literal'; sh:nodeKind sh:IRIOrLiteral.",
            ""
        )
        .conforms
    );
    assert!(
        validate(
            "<urn:S> sh:targetNode <urn:iri>; sh:nodeKind (sh:TripleTerm sh:IRI).",
            ""
        )
        .conforms
    );
}

#[test]
fn property_type_lists_check_each_value_once() {
    let report = validate(
        "<urn:S> sh:targetNode <urn:x>; sh:property [sh:path <urn:p>; sh:datatype (xsd:string xsd:boolean); sh:nodeKind (sh:Literal sh:IRI)].",
        "<urn:x> <urn:p> 'ok', true, 7.",
    );
    assert_eq!(result_count(&report), 1);
}

#[test]
fn equals_sequence_path_compares_sets_in_both_directions() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:property [sh:path <urn:p>; sh:equals (<urn:via> <urn:value>)].";
    assert!(
        validate(
            shapes,
            "<urn:x> <urn:p> 'a'; <urn:via> <urn:y>. <urn:y> <urn:value> 'a'."
        )
        .conforms
    );
    let report = validate(
        shapes,
        "<urn:x> <urn:p> 'a'; <urn:via> <urn:y>. <urn:y> <urn:value> 'b'.",
    );
    assert_eq!(result_count(&report), 2);
}

#[test]
fn disjoint_sequence_path_reports_only_intersection_values() {
    let shapes = "<urn:S> sh:targetNode <urn:x>; sh:property [sh:path <urn:p>; sh:disjoint (<urn:via> <urn:value>)].";
    assert!(
        validate(
            shapes,
            "<urn:x> <urn:p> 'a'; <urn:via> <urn:y>. <urn:y> <urn:value> 'b'."
        )
        .conforms
    );
    let report = validate(
        shapes,
        "<urn:x> <urn:p> 'a', 'b'; <urn:via> <urn:y>. <urn:y> <urn:value> 'b'.",
    );
    assert_eq!(result_count(&report), 1);
}

#[test]
fn pair_parameters_use_general_property_paths() {
    let data = "<urn:x> <urn:p> 'a'. <urn:y> <urn:parent> <urn:x>; <urn:value> 'a'.";
    assert!(validate("<urn:S> sh:targetNode <urn:x>; sh:property [sh:path <urn:p>; sh:equals ([sh:inversePath <urn:parent>] <urn:value>)].", data).conforms);
    assert_eq!(
        result_count(&validate(
            "<urn:S> sh:targetNode <urn:x>; sh:disjoint [sh:inversePath (<urn:p> <urn:parent>)].",
            "<urn:x> <urn:p> <urn:z>. <urn:z> <urn:parent> <urn:x>."
        )),
        1
    );
}

#[test]
fn malformed_lists_and_illegal_node_kind_members_fail_at_compile_time() {
    for declaration in [
        "sh:datatype [rdf:first xsd:string; rdf:rest []]",
        "sh:class [rdf:first <urn:A>; rdf:first <urn:B>; rdf:rest rdf:nil]",
        "sh:nodeKind (sh:IRIOrLiteral)",
        "sh:nodeKind (<urn:Unknown>)",
        "sh:datatype ('not an IRI')",
        "sh:class ('not an IRI')",
        "sh:equals (<urn:only>)",
        "sh:disjoint [sh:inversePath 'not a path']",
    ] {
        assert!(
            compile(&format!("<urn:S> sh:targetNode <urn:x>; {declaration}.")).is_err(),
            "{declaration}"
        );
    }
    assert!(compile("<urn:S> sh:targetNode <urn:x>; sh:datatype _:list. _:list rdf:first xsd:string; rdf:rest _:list.").is_err());
}
