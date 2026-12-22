//! pySHACL 0.40.2 `stringify_node` binds `sh` with `override=False, replace=False`:
//! a caller's own prefix for the SHACL namespace wins, and a caller's `sh` for another
//! namespace moves the SHACL default to `sh1`.
use super::*;
use oxigraph::io::RdfFormat;

fn node_kind_message(namespaces: &[(String, String)]) -> String {
    let shapes = crate::IndexedShapesSource::parse_graph(
        "<urn:S> a <http://www.w3.org/ns/shacl#PropertyShape>; \
         <http://www.w3.org/ns/shacl#targetNode> <urn:s>; \
         <http://www.w3.org/ns/shacl#path> <urn:p>; \
         <http://www.w3.org/ns/shacl#nodeKind> <http://www.w3.org/ns/shacl#BlankNodeOrIRI>.",
        RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let program =
        CompiledShapes::compile_with_namespaces(shapes, false, false, namespaces).unwrap();
    let mut data =
        crate::parse_graph("<urn:s> <urn:p> \"text\".", RdfFormat::Turtle, None).unwrap();
    let report = program.validate(&mut data, Options::default()).unwrap();
    let messages: Vec<_> = report
        .graph
        .iter()
        .filter(|quad| quad.predicate == iri(SH, "resultMessage").as_ref())
        .map(|quad| match quad.object {
            TermRef::Literal(value) => value.value().to_owned(),
            _ => panic!("result message must be a Literal"),
        })
        .collect();
    assert_eq!(messages.len(), 1);
    messages.into_iter().next().unwrap()
}

#[test]
fn a_caller_prefix_for_the_shacl_namespace_replaces_the_sh_default() {
    let namespaces = [("shacl".to_owned(), SH.to_owned())];
    assert_eq!(
        node_kind_message(&namespaces),
        "Value is not of Node Kind shacl:BlankNodeOrIRI"
    );
}

#[test]
fn a_caller_sh_for_another_namespace_moves_the_shacl_default_to_sh1() {
    let namespaces = [("sh".to_owned(), "urn:other#".to_owned())];
    assert_eq!(
        node_kind_message(&namespaces),
        "Value is not of Node Kind sh1:BlankNodeOrIRI"
    );
}

#[test]
fn without_caller_namespaces_the_shacl_default_is_sh() {
    assert_eq!(
        node_kind_message(&[]),
        "Value is not of Node Kind sh:BlankNodeOrIRI"
    );
}
