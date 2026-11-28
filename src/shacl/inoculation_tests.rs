//! Inoculation stages pySHACL's ontology copy privately over a borrowed source.
use oxigraph::io::RdfFormat;
use oxigraph::model::*;
use oxigraph::store::Store;
use pyshacl_turbo_engine::GraphRead;

use super::*;

const ONTOLOGY: &str = "<urn:Child> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:Parent> .\n<urn:Child> <urn:note> \"ignored\" .\n";

fn ontology() -> Dataset {
    pyshacl_turbo_engine::parse_graph(ONTOLOGY, RdfFormat::NTriples, None).unwrap()
}

fn axiom(graph: GraphNameRef<'_>) -> QuadRef<'_> {
    QuadRef::new(
        NamedNodeRef::new_unchecked("urn:Child"),
        NamedNodeRef::new_unchecked("http://www.w3.org/2000/01/rdf-schema#subClassOf"),
        NamedNodeRef::new_unchecked("urn:Parent"),
        graph,
    )
}

#[test]
fn destination_follows_pyshacl_graph_and_dataset_targets() {
    assert_eq!(InoculationScope::destination(true), GraphName::DefaultGraph);
    assert_eq!(
        InoculationScope::destination(false),
        NamedNode::new_unchecked("urn:pyshacl:inoculation").into()
    );
}

#[test]
fn staged_rows_are_visible_in_the_overlay_and_absent_from_the_source() {
    let store = Store::new().unwrap();
    let transaction = store.start_transaction().unwrap();
    let ontology = ontology();
    let destination = InoculationScope::destination(false);
    let overlay = InoculationScope::stage(&transaction, &ontology, destination.clone()).unwrap();
    let staged = overlay
        .matching_quads(None, None, None, Some(destination.as_ref()))
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    // Only the schema axiom is inoculated; the unrecognized annotation is not.
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0].as_ref(), axiom(destination.as_ref()).into());
    let delta = overlay.into_delta();
    assert_eq!(delta.additions().count(), 1);
    assert_eq!(transaction.len().unwrap(), 0);
}

#[test]
fn a_row_already_in_the_destination_is_not_staged_again() {
    let store = Store::new().unwrap();
    let mut transaction = store.start_transaction().unwrap();
    transaction.insert(axiom(GraphNameRef::DefaultGraph));
    let ontology = ontology();
    let overlay =
        InoculationScope::stage(&transaction, &ontology, GraphName::DefaultGraph).unwrap();
    assert_eq!(overlay.into_delta().additions().count(), 0);
}

#[test]
fn a_failing_source_read_aborts_staging() {
    struct Failing;
    impl GraphRead for Failing {
        fn selected_focus_source(&self) -> Option<&dyn pyshacl_turbo_engine::SelectedFocusSource> {
            None
        }
        fn selected_value_source(&self) -> Option<&dyn pyshacl_turbo_engine::SelectedValueSource> {
            None
        }
        fn boolean_object_state(
            &self,
            _row: &GeneralizedQuad,
        ) -> pyshacl_turbo_engine::Result<Option<pyshacl_turbo_engine::BuiltinBooleanState>>
        {
            Ok(None)
        }
        fn matching_quads<'a>(
            &'a self,
            _: Option<TermRef<'_>>,
            _: Option<TermRef<'_>>,
            _: Option<TermRef<'_>>,
            _: Option<GraphNameRef<'_>>,
        ) -> impl Iterator<Item = pyshacl_turbo_engine::Result<GeneralizedQuad>> + use<'a> {
            std::iter::once(Err(pyshacl_turbo_engine::Error::Runtime(
                "read failed".into(),
            )))
        }
        fn named_graphs(
            &self,
        ) -> impl Iterator<Item = pyshacl_turbo_engine::Result<NamedOrBlankNode>> + '_ {
            std::iter::empty()
        }
        fn contains_named_graph(&self, _: &NamedOrBlankNode) -> pyshacl_turbo_engine::Result<bool> {
            Ok(false)
        }
    }
    let ontology = ontology();
    let failure = InoculationScope::stage(&Failing, &ontology, GraphName::DefaultGraph)
        .err()
        .unwrap();
    assert!(failure.to_string().contains("read failed"));
}
