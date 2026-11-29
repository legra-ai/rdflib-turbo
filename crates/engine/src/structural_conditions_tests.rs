//! Core 1.2 condition declarations retain native references without evaluation.

use super::*;
use oxigraph::io::RdfFormat;

#[test]
fn shape_conditions_retain_iri_and_blank_node_references() {
    for property in [false, true] {
        let shape = iri("urn:", "shape");
        let path = iri("urn:", "p");
        let body = if property {
            "<urn:shape> a sh:PropertyShape; sh:path <urn:p>; sh:condition <urn:ready>, _:condition."
        } else {
            "<urn:shape> a sh:NodeShape; sh:condition <urn:ready>, _:condition."
        };
        let graph = crate::parse_graph(
            &format!("@prefix sh: <{SH}>. {body}"),
            RdfFormat::Turtle,
            None,
        )
        .unwrap();
        let paths = HashMap::from([(Term::from(path.clone()), model::ShaclPath::Predicate(path))]);
        let declaration = read_shape(
            &graph,
            &shape.into(),
            &paths,
            false,
            &Functions::default(),
            &[],
            Default::default(),
        )
        .unwrap();
        let conditions = match declaration {
            ShapeDeclaration::Node(shape) => shape.conditions,
            ShapeDeclaration::Property(shape) => shape.conditions,
        };
        assert_eq!(conditions.len(), 2);
        assert!(conditions.contains(&iri("urn:", "ready").into()));
        assert!(conditions.contains(&BlankNode::new("condition").unwrap().into()));
    }
}

#[test]
fn shape_conditions_remain_annotations_in_the_pyshacl_profile() {
    for advanced in [false, true] {
        for value in ["<urn:missing>", "[sh:class <urn:Missing>]", "'metadata'"] {
            let shapes = crate::IndexedShapesSource::parse_graph(
                &format!("@prefix sh: <{SH}>. <urn:S> a sh:NodeShape; sh:targetNode 'literal'; sh:nodeKind sh:IRI; sh:condition {value}."),
                RdfFormat::Turtle,
                None,
            ).unwrap();
            let program = crate::CompiledShapes::compile(shapes, advanced).unwrap();
            let report = program
                .validate_readonly(&Dataset::new(), crate::Options::default())
                .unwrap();
            // ADR 0078: sh:condition is metadata for this pySHACL profile. A false
            // Core 1.2 condition must not silently suppress the outer violation.
            assert!(!report.conforms);
            assert!(report.text.contains("NodeKindConstraintComponent"));
        }
    }
}
