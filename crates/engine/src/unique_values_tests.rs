//! Target-wide SHACL 1.2 uniqueness, including nested and filtered focus.
use crate::RdfSyntax;
use crate::*;
use oxigraph::model::*;

fn shape(parameter: &str) -> CompiledShapes {
    let text = format!(
        "@prefix sh: <http://www.w3.org/ns/shacl#>. <urn:S> sh:targetClass <urn:C>; sh:uniqueValuesFor {parameter}."
    );
    CompiledShapes::compile(
        IndexedShapesSource::parse_graph(&text, RdfSyntax::Turtle, None).unwrap(),
        false,
    )
    .unwrap()
}

fn data(text: &str) -> Dataset {
    crate::parse_graph(text, RdfSyntax::Turtle, None).unwrap()
}

fn violations(report: &ValidationReport, component: &str) -> usize {
    let component = NamedNode::new(format!("http://www.w3.org/ns/shacl#{component}")).unwrap();
    report
        .graph
        .iter()
        .filter(|q| {
            q.predicate.as_str() == "http://www.w3.org/ns/shacl#sourceConstraintComponent"
                && q.object == component.as_ref().into()
        })
        .count()
}

#[test]
fn unique_values_uses_declared_targets_and_reports_each_duplicate_once() {
    let mut graph = data(
        "<urn:a> a <urn:C>; <urn:id> 'dup'. <urn:b> a <urn:C>; <urn:id> 'dup'. <urn:c> a <urn:C>; <urn:id> 'dup'. <urn:valid> a <urn:C>; <urn:id> 'unique'. <urn:outside> <urn:id> 'unique'.",
    );
    let report = shape("<urn:id>")
        .validate(&mut graph, Options::default())
        .unwrap();
    assert!(!report.conforms);
    assert_eq!(violations(&report, "UniqueValuesForConstraintComponent"), 3);
    assert!(
        !report
            .graph
            .iter()
            .any(|q| q.predicate.as_str() == "http://www.w3.org/ns/shacl#value")
    );
}

#[test]
fn unique_values_compares_complete_property_sets_and_ignores_empty_keys() {
    let mut graph = data(
        "<urn:a> a <urn:C>; <urn:p> 1,2; <urn:q> 'x'. <urn:b> a <urn:C>; <urn:p> 2,1; <urn:q> 'x'. <urn:c> a <urn:C>; <urn:p> 1,2,3; <urn:q> 'x'. <urn:d> a <urn:C>. <urn:e> a <urn:C>. <urn:f> a <urn:C>; <urn:p> 1,2; <urn:q> 'y'.",
    );
    let report = shape("(<urn:p> <urn:q>)")
        .validate(&mut graph, Options::default())
        .unwrap();
    assert!(!report.conforms);
    assert_eq!(violations(&report, "UniqueValuesForConstraintComponent"), 2);
}

#[test]
fn unique_values_focus_filter_does_not_shrink_the_comparison_targets() {
    let mut graph = data("<urn:a> a <urn:C>; <urn:id> 'dup'. <urn:b> a <urn:C>; <urn:id> 'dup'.");
    let options = Options {
        focus_nodes: vec![NamedNode::new("urn:a").unwrap().into()],
        ..Options::default()
    };
    let report = shape("<urn:id>").validate(&mut graph, options).unwrap();
    assert!(!report.conforms);
    assert_eq!(violations(&report, "UniqueValuesForConstraintComponent"), 1);
}

#[test]
fn unique_values_nested_focus_outside_targets_is_compared_with_declared_targets() {
    let shapes = IndexedShapesSource::parse_graph("@prefix sh: <http://www.w3.org/ns/shacl#>. <urn:S> sh:targetClass <urn:C>; sh:uniqueValuesFor <urn:id>. <urn:Outer> sh:targetNode <urn:outside>; sh:node <urn:S>.", RdfSyntax::Turtle, None).unwrap();
    let mut graph = data("<urn:a> a <urn:C>; <urn:id> 'dup'. <urn:outside> <urn:id> 'dup'.");
    let program = CompiledShapes::compile(shapes, false).unwrap();
    let options = Options {
        use_shapes: vec![NamedNode::new("urn:Outer").unwrap().into()],
        ..Options::default()
    };
    let report = program.validate(&mut graph, options).unwrap();
    assert!(!report.conforms);
    assert_eq!(violations(&report, "NodeConstraintComponent"), 1);
    assert_eq!(violations(&report, "UniqueValuesForConstraintComponent"), 1);
}

#[test]
fn unique_values_rejects_non_iri_properties_and_malformed_lists() {
    for parameter in [
        "1",
        "(<urn:p> 1)",
        "[<http://www.w3.org/1999/02/22-rdf-syntax-ns#first> <urn:p>]",
    ] {
        let text = format!(
            "@prefix sh: <http://www.w3.org/ns/shacl#>. <urn:S> sh:targetNode <urn:a>; sh:uniqueValuesFor {parameter}."
        );
        let result = CompiledShapes::compile(
            IndexedShapesSource::parse_graph(&text, RdfSyntax::Turtle, None).unwrap(),
            false,
        );
        assert!(
            result.is_err(),
            "accepted malformed declaration: {parameter}"
        );
    }
}

#[test]
fn unique_values_sparql_targets_keep_original_limit_before_membership() {
    let source = "@prefix sh: <http://www.w3.org/ns/shacl#>. <urn:S> a sh:NodeShape; sh:uniqueValuesFor <urn:id>; sh:target [a sh:SPARQLTarget; sh:select 'SELECT ?this WHERE { VALUES ?this { <urn:a> <urn:b> } } ORDER BY ?this LIMIT 1'].";
    let program = CompiledShapes::compile(
        IndexedShapesSource::parse_graph(source, RdfSyntax::Turtle, None).unwrap(),
        true,
    )
    .unwrap();
    for (a, b, expected) in [("one", "dup", true), ("dup", "one", false)] {
        let mut graph = data(&format!(
            "<urn:a> <urn:id> '{a}'. <urn:b> <urn:id> '{b}'. <urn:outside> <urn:id> 'dup'."
        ));
        let options = Options {
            use_shapes: vec![NamedNode::new("urn:S").unwrap().into()],
            focus_nodes: vec![NamedNode::new("urn:outside").unwrap().into()],
            ..Options::default()
        };
        assert_eq!(
            program.validate(&mut graph, options).unwrap().conforms,
            expected
        );
    }
}

#[test]
fn unique_values_resolves_each_core_target_family_and_subclasses() {
    for target in [
        "sh:targetNode <urn:a>, <urn:b>",
        "sh:targetClass <urn:Parent>",
        "a sh:NodeShape, <http://www.w3.org/2000/01/rdf-schema#Class>",
        "sh:targetSubjectsOf <urn:tag>",
        "sh:targetObjectsOf <urn:link>",
    ] {
        let source = format!(
            "@prefix sh: <http://www.w3.org/ns/shacl#>. <urn:S> sh:uniqueValuesFor <urn:id>; {target}."
        );
        let program = CompiledShapes::compile(
            IndexedShapesSource::parse_graph(&source, RdfSyntax::Turtle, None).unwrap(),
            false,
        )
        .unwrap();
        let mut graph = data(
            "<urn:a> a <urn:Child>, <urn:S>; <urn:id> 'dup'; <urn:tag> true. <urn:b> a <urn:Child>, <urn:S>; <urn:id> 'dup'; <urn:tag> true. <urn:Child> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:Parent>. <urn:owner> <urn:link> <urn:a>, <urn:b>.",
        );
        let report = program.validate(&mut graph, Options::default()).unwrap();
        assert!(!report.conforms, "{target}");
        assert_eq!(
            violations(&report, "UniqueValuesForConstraintComponent"),
            2,
            "{target}"
        );
    }
}
