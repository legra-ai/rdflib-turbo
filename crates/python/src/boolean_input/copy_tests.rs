use pyshacl_turbo_engine::GraphRead;

use super::*;

fn quad(predicate: &str, graph: GraphName) -> Quad {
    Quad::new(
        NamedNode::new_unchecked("urn:s"),
        NamedNode::new_unchecked(predicate),
        Literal::new_simple_literal("value"),
        graph,
    )
}

#[test]
fn a_copy_is_read_through_the_native_store_indexes() {
    let named = GraphName::NamedNode(NamedNode::new_unchecked("urn:g"));
    let builder = InputCopyBuilder::new().unwrap();
    let mut transaction = builder.transaction().unwrap();
    for row in [
        quad("urn:p", GraphName::DefaultGraph),
        quad("urn:p", GraphName::DefaultGraph),
        quad("urn:q", named.clone()),
    ] {
        transaction.insert(&row);
    }
    transaction.commit().unwrap();
    let copy = builder.finish();

    let rows: Vec<Quad> = copy
        .quads()
        .collect::<pyshacl_turbo_engine::Result<_>>()
        .unwrap();
    assert_eq!(rows.len(), 2, "a copy is a set of quads");
    assert!(
        copy.contains(quad("urn:q", named.clone()).as_ref())
            .unwrap()
    );
    assert!(
        !copy
            .contains(quad("urn:q", GraphName::DefaultGraph).as_ref())
            .unwrap()
    );

    let read = copy.read();
    let p = NamedNode::new_unchecked("urn:p");
    let matched: Vec<_> = read
        .matching_quads(None, Some(p.as_ref().into()), None, None)
        .collect::<pyshacl_turbo_engine::Result<_>>()
        .unwrap();
    assert_eq!(matched.len(), 1);
    assert!(
        GraphRead::contains_named_graph(
            read,
            &NamedOrBlankNode::NamedNode(NamedNode::new_unchecked("urn:g"))
        )
        .unwrap()
    );
}
