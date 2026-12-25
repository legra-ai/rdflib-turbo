//! TripleRule cardinality failures preserve the pinned pySHACL error contract.

use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::{CompiledShapes, Error, IndexedShapesSource};

#[test]
fn missing_and_duplicate_rule_roles_are_reference_runtime_errors() {
    for role in ["subject", "predicate", "object"] {
        for duplicate in [false, true] {
            let mut text = String::from(
                "@prefix sh: <http://www.w3.org/ns/shacl#> . \
                 <urn:shape> sh:targetNode <urn:focus>; sh:rule <urn:rule>. \
                 <urn:rule> a sh:TripleRule.",
            );
            for property in ["subject", "predicate", "object"] {
                if property != role || duplicate {
                    text.push_str(&format!(" <urn:rule> sh:{property} <urn:{property}>."));
                }
            }
            if duplicate {
                text.push_str(&format!(" <urn:rule> sh:{role} <urn:duplicate>."));
            }
            let source = IndexedShapesSource::parse_graph(&text, RdfSyntax::Turtle, None).unwrap();
            let error = match CompiledShapes::compile(source, true) {
                Ok(_) => panic!("Malformed TripleRule compiled"),
                Err(error) => error,
            };
            let prefix = if duplicate { "Too many" } else { "No" };
            assert!(matches!(error, Error::RuleCardinality(_)), "{error:?}");
            assert_eq!(error.to_string(), format!("{prefix} sh:{role}"));
        }
    }
}
