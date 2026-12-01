//! The outward store description names capabilities, never the implementation.
use oxigraph::store::Store;
use rdf_structural_model::LanguageTag;
use store_facade_model::vocabulary::{
    EXACT_LITERAL_PRESERVATION, NAMED_GRAPHS, RDF12_TERMS, SPARQL11_QUERY, SPARQL11_UPDATE,
    TRANSACTIONS, UNION_DEFAULT_GRAPH,
};
use store_facade_model::{
    FacadeError, RequiredCapabilities, StoreDescription, StoreIri, StoreSlug,
};
use turbo_store::{DescribedStore, ForkStore};

fn description() -> StoreDescription {
    ForkStore::new(Store::new().expect("memory store"))
        .description(
            StoreIri::try_new("https://example.org/store/sales").expect("absolute IRI"),
            StoreSlug::try_new("sales").expect("slug"),
        )
        .label(LanguageTag::try_new("en".to_owned()).expect("tag"), "Sales")
        .build()
        .expect("valid description")
}

#[test]
fn the_fork_store_describes_exactly_what_it_serves() {
    let description = description();
    let required = [
        SPARQL11_QUERY,
        SPARQL11_UPDATE,
        EXACT_LITERAL_PRESERVATION,
        TRANSACTIONS,
        NAMED_GRAPHS,
    ];
    for capability in required {
        assert!(
            description.capabilities().contains(&capability.into()),
            "{capability:?}"
        );
    }
    let expected = required.len() + usize::from(cfg!(feature = "rdf-12"));
    assert_eq!(description.capabilities().len(), expected);
    assert_eq!(
        description.capabilities().contains(&RDF12_TERMS.into()),
        cfg!(feature = "rdf-12")
    );
    assert!(matches!(
        description.require(&RequiredCapabilities::single(UNION_DEFAULT_GRAPH)),
        Err(FacadeError::MissingCapabilities(_))
    ));
}

#[test]
fn the_description_round_trips_as_rdf_and_hides_the_implementation() {
    let description = description();
    let triples: Vec<_> = description.triples().collect(); // bounded: one small description
    let read =
        StoreDescription::from_triples(description.iri().clone(), &triples).expect("readable");
    assert_eq!(read, description);
    for triple in &triples {
        let text = format!("{triple:?}").to_ascii_lowercase();
        for implementation in ["oxigraph", "rocksdb", "turbo", "fork"] {
            assert!(
                !text.contains(implementation),
                "{implementation} leaked into {text}"
            );
        }
    }
}
