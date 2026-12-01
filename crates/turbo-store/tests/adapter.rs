//! Exact scans, pinned snapshots and journaled staging over the fork store.
use oxigraph::model::{GeneralizedQuad, GraphName, GraphNameRef, Literal, NamedNode};
use oxigraph::store::{LexicalQuad, Store};
use store_facade_model::StoreIri;
use turbo_store::{
    BlankNodeScope, CommittedJournal, ExactScan, ForkStore, GraphScope, JournaledStaging,
    PinnedSnapshots, QuadPattern, StagedJournal, StoreError, TermBridge,
};

fn quad(subject: &str, object: &str, graph: Option<&str>) -> GeneralizedQuad {
    GeneralizedQuad::new(
        NamedNode::new_unchecked(subject),
        NamedNode::new_unchecked("urn:p"),
        Literal::new_simple_literal(object),
        graph.map_or(GraphName::DefaultGraph, |graph| {
            NamedNode::new_unchecked(graph).into()
        }),
    )
}

fn stored(rows: impl Iterator<Item = Result<LexicalQuad, StoreError>>) -> Vec<GeneralizedQuad> {
    let bridge = TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/adapter").expect("absolute IRI"),
    ));
    let mut quads: Vec<_> = rows // bounded: a handful of test rows
        .map(|row| {
            let row = row.expect("readable");
            bridge
                .storage_quad(&bridge.borrow_lexical_quad(&row).expect("model form"))
                .expect("storage")
        })
        .collect();
    quads.sort_by_key(|quad| format!("{quad:?}"));
    quads
}

fn store_with(quads: &[GeneralizedQuad]) -> ForkStore {
    let store = ForkStore::new(Store::new().expect("memory store"));
    let mut journal = store.begin_journal().expect("writer");
    for quad in quads {
        journal.stage_insert(quad.as_ref());
    }
    drop(journal.commit().expect("committed"));
    store
}

#[test]
fn graph_scope_selects_one_graph_or_every_graph_without_a_union() {
    let default = quad("urn:a", "default", None);
    let named = quad("urn:a", "named", Some("urn:g"));
    let store = store_with(&[default.clone(), named.clone()]);
    let everything = stored(store.scan(QuadPattern::everything()));
    assert_eq!(everything.len(), 2);
    let in_default =
        QuadPattern::everything().in_scope(GraphScope::Graph(GraphNameRef::DefaultGraph));
    assert_eq!(
        stored(store.scan(in_default)),
        std::slice::from_ref(&default)
    );
    let graph = NamedNode::new_unchecked("urn:g");
    let in_named = QuadPattern::everything().in_scope(GraphScope::Graph(graph.as_ref().into()));
    assert_eq!(stored(store.scan(in_named)), std::slice::from_ref(&named));
    let by_object = QuadPattern::everything().object(named.object.as_ref());
    assert_eq!(stored(store.scan(by_object)), [named]);
    assert!(store.contains(default.as_ref()).expect("readable"));
    assert!(
        !store
            .contains(quad("urn:a", "absent", None).as_ref())
            .expect("readable")
    );
}

#[test]
fn a_pinned_snapshot_ignores_later_commits() {
    let first = quad("urn:a", "first", None);
    let later = quad("urn:b", "later", None);
    let store = store_with(std::slice::from_ref(&first));
    let snapshot = store.pin_snapshot();
    let mut journal = store.begin_journal().expect("writer");
    journal.stage_insert(later.as_ref());
    journal.stage_remove(first.as_ref());
    drop(journal.commit().expect("committed"));
    assert_eq!(
        stored(snapshot.scan(QuadPattern::everything())),
        std::slice::from_ref(&first)
    );
    assert!(snapshot.contains(first.as_ref()).expect("readable"));
    assert!(!snapshot.contains(later.as_ref()).expect("readable"));
    assert_eq!(stored(store.scan(QuadPattern::everything())), [later]);
    drop(store);
    assert_eq!(stored(snapshot.scan(QuadPattern::everything())), [first]);
}

#[test]
fn a_journal_reads_its_own_writes_and_returns_only_real_changes() {
    let kept = quad("urn:a", "kept", None);
    let removed = quad("urn:a", "removed", None);
    let added = quad("urn:a", "added", None);
    let absent = quad("urn:a", "absent", None);
    let store = store_with(&[kept.clone(), removed.clone()]);
    let mut journal = store.begin_journal().expect("writer");
    journal.stage_insert(kept.as_ref());
    journal.stage_insert(added.as_ref());
    journal.stage_remove(removed.as_ref());
    journal.stage_remove(absent.as_ref());
    assert!(journal.contains(added.as_ref()).expect("readable"));
    assert!(!journal.contains(removed.as_ref()).expect("readable"));
    assert_eq!(stored(journal.scan(QuadPattern::everything())).len(), 2);
    assert!(
        !store.contains(added.as_ref()).expect("readable"),
        "uncommitted writes stay private"
    );
    let (additions, removals) = journal.commit().expect("committed").into_changes();
    assert_eq!(stored(additions), [added]);
    assert_eq!(stored(removals), [removed]);
}

#[test]
fn model_quads_stage_through_the_bridge() {
    let bridge = TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/adapter").expect("absolute IRI"),
    ));
    let original = quad("urn:a", "model", Some("urn:g"));
    let model = bridge.borrow_quad(original.as_ref()).expect("model form");
    let store = store_with(&[]);
    let mut journal = store.begin_journal().expect("writer");
    journal.stage_model_insert(&bridge, &model).expect("staged");
    drop(journal.commit().expect("committed"));
    assert!(store.contains(original.as_ref()).expect("readable"));
    let mut journal = store.begin_journal().expect("writer");
    journal.stage_model_remove(&bridge, &model).expect("staged");
    let (additions, removals) = journal.commit().expect("committed").into_changes();
    assert_eq!(additions.count(), 0);
    assert_eq!(stored(removals), [original]);
}

#[test]
fn a_journal_that_cannot_convert_stages_nothing() {
    let bridge = TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/adapter").expect("absolute IRI"),
    ));
    let foreign = TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/other").expect("absolute IRI"),
    ));
    let blank = GeneralizedQuad::new(
        oxigraph::model::BlankNode::new_unchecked("b"),
        NamedNode::new_unchecked("urn:p"),
        NamedNode::new_unchecked("urn:o"),
        GraphName::DefaultGraph,
    );
    let model = foreign.borrow_quad(blank.as_ref()).expect("model form");
    let store = store_with(&[]);
    let mut journal = store.begin_journal().expect("writer");
    assert!(matches!(
        journal.stage_model_insert(&bridge, &model),
        Err(StoreError::Bridge(
            turbo_store::TermBridgeError::ForeignBlankNodeScope { .. }
        ))
    ));
    assert!(matches!(
        journal.stage_model_remove(&bridge, &model),
        Err(StoreError::Bridge(_))
    ));
    let (additions, removals) = journal.commit().expect("committed").into_changes();
    assert_eq!((additions.count(), removals.count()), (0, 0));
}
