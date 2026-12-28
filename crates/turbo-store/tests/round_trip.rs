//! Lossless round trips between the storage encoding and model terms.
mod support;

use oxigraph::model::GeneralizedQuad;
use oxigraph::store::Store;
use store_facade_model::StoreIri;
use support::corpus::Corpus;
use turbo_store::{
    BlankNodeScope, ExactScan, ForkStore, IntoOwnedModel, JournaledStaging, OwnedQuad, QuadPattern,
    StagedJournal, TermBridge,
};

const CASES: u64 = 4_000;

fn bridge() -> TermBridge {
    TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/round-trip").expect("absolute IRI"),
    ))
}

fn owned_model(bridge: &TermBridge, quad: &GeneralizedQuad) -> OwnedQuad {
    bridge
        .borrow_quad(quad.as_ref())
        .expect("every generated quad has a model form")
        .into_owned_model()
        .expect("bridge output is valid model input")
}

/// Storage term → borrowed model → storage term is the identity, for every
/// term kind in every generalized position, and owned model values survive
/// the reverse trip unchanged.
#[test]
fn generated_quads_round_trip_without_storage() {
    let bridge = bridge();
    let mut corpus = Corpus::new(0x5eed_0079);
    for _ in 0..CASES {
        let quad = corpus.quad();
        let model = bridge.borrow_quad(quad.as_ref()).expect("model form");
        assert_eq!(bridge.storage_quad(&model).expect("storage form"), quad);
        let owned = owned_model(&bridge, &quad);
        assert_eq!(
            bridge.storage_quad(&owned).expect("owned storage form"),
            quad
        );
        assert_eq!(
            bridge.storage_quad(&owned.as_ref()).expect("re-borrowed"),
            quad
        );
        let back = owned_model(&bridge, &bridge.storage_quad(&owned).expect("storage form"));
        assert_eq!(back, owned);
    }
}

/// The same trip through the actual store: inserted rows come back as leased
/// lexical rows whose model terms convert back to exactly the inserted quad.
#[test]
fn stored_quads_round_trip_through_leased_rows() {
    let bridge = bridge();
    let store = ForkStore::new(Store::new().expect("memory store"));
    let mut corpus = Corpus::new(0x0e8a_c7ed);
    let quads: Vec<_> = (0..CASES / 4).map(|_| corpus.quad()).collect(); // bounded: test corpus
    let mut journal = store.begin_journal().expect("writer");
    for quad in &quads {
        journal
            .stage_model_insert(&bridge, &owned_model(&bridge, quad))
            .expect("staged");
    }
    drop(journal.commit().expect("committed"));
    for quad in &quads {
        let exact = QuadPattern::everything()
            .subject(quad.subject.as_ref())
            .predicate(quad.predicate.as_ref())
            .object(quad.object.as_ref())
            .in_scope(turbo_store::GraphScope::Graph(quad.graph_name.as_ref()));
        let rows: Vec<_> = store.scan(exact).collect(); // bounded: one exact quad
        assert_eq!(rows.len(), 1, "exactly one stored row for {quad:?}");
        let row = rows.into_iter().next().expect("row").expect("readable");
        let model = bridge.borrow_lexical_quad(&row).expect("model form");
        assert_eq!(bridge.storage_quad(&model).expect("storage form"), *quad);
        assert_eq!(
            model.into_owned_model().expect("owned"),
            owned_model(&bridge, quad)
        );
        assert!(store.contains(quad.as_ref()).expect("readable"));
    }
}

/// Literal spellings are terms, not values: none is canonicalized.
#[test]
fn exact_lexical_forms_are_distinct_terms() {
    let bridge = bridge();
    let store = ForkStore::new(Store::new().expect("memory store"));
    let subject = oxigraph::model::NamedNode::new_unchecked("urn:s");
    let predicate = oxigraph::model::NamedNode::new_unchecked("urn:p");
    let spellings = ["1", "01", "+1", "1.0"];
    let mut journal = store.begin_journal().expect("writer");
    for spelling in spellings {
        let object = oxigraph::model::Literal::new_typed_literal(
            spelling,
            oxigraph::model::vocab::xsd::INTEGER,
        );
        journal.stage_insert(
            GeneralizedQuad::new(
                subject.clone(),
                predicate.clone(),
                object,
                oxigraph::model::GraphName::DefaultGraph,
            )
            .as_ref(),
        );
    }
    drop(journal.commit().expect("committed"));
    let mut read: Vec<String> = store // bounded: four rows
        .scan(QuadPattern::everything())
        .map(|row| {
            let row = row.expect("readable");
            let quad = bridge.borrow_lexical_quad(&row).expect("model form");
            match quad.triple().object() {
                turbo_store::BorrowedTerm::Literal(literal) => literal.lexical().to_owned(),
                other => panic!("unexpected object {other:?}"),
            }
        })
        .collect();
    read.sort_unstable();
    assert_eq!(read, ["+1", "01", "1", "1.0"]);
}

/// The generated corpus reaches every term kind in every position; a
/// generator change cannot silently narrow the round-trip tests above.
#[test]
fn corpus_covers_every_term_kind_and_position() {
    use oxigraph::model::{GraphName, Term};
    let mut seen = std::collections::BTreeSet::new(); // bounded: a fixed set of kind names
    let mut corpus = Corpus::new(0x5eed_0079);
    for _ in 0..CASES {
        let quad = corpus.quad();
        for (position, term) in [
            ("subject", &quad.subject),
            ("predicate", &quad.predicate),
            ("object", &quad.object),
        ] {
            let kind = match term {
                Term::NamedNode(_) => "iri",
                Term::BlankNode(_) => "blank",
                Term::Literal(literal) if literal.direction_name().is_some() => "directional",
                Term::Literal(literal) if literal.language_tag().is_some() => "language",
                Term::Literal(literal) if !literal.has_explicit_datatype() => "simple",
                Term::Literal(literal)
                    if literal.datatype() == oxigraph::model::vocab::xsd::STRING =>
                {
                    "explicit-string"
                }
                Term::Literal(_) => "typed",
                #[cfg(feature = "rdf-12")]
                Term::Triple(triple) if matches!(triple.object, Term::Triple(_)) => "nested-triple",
                #[cfg(feature = "rdf-12")]
                Term::Triple(_) => "triple",
            };
            seen.insert(format!("{position}:{kind}"));
        }
        seen.insert(
            match quad.graph_name {
                GraphName::DefaultGraph => "graph:default",
                GraphName::NamedNode(_) => "graph:iri",
                GraphName::BlankNode(_) => "graph:blank",
            }
            .to_owned(),
        );
    }
    let mut kinds = vec![
        "iri",
        "blank",
        "language",
        "simple",
        "explicit-string",
        "typed",
    ];
    if cfg!(feature = "rdf-12") {
        kinds.extend(["directional", "triple", "nested-triple"]);
    }
    for position in ["subject", "predicate", "object"] {
        for kind in &kinds {
            assert!(
                seen.contains(&format!("{position}:{kind}")),
                "{position}:{kind} never generated"
            );
        }
    }
    for graph in ["graph:default", "graph:iri", "graph:blank"] {
        assert!(seen.contains(graph), "{graph} never generated");
    }
}

/// Literal direction, as a name, in every build.
trait DirectionName {
    fn direction_name(&self) -> Option<&'static str>;
}

impl DirectionName for oxigraph::model::Literal {
    #[cfg(feature = "rdf-12")]
    fn direction_name(&self) -> Option<&'static str> {
        self.direction().map(|direction| match direction {
            oxigraph::model::BaseDirection::Ltr => "ltr",
            oxigraph::model::BaseDirection::Rtl => "rtl",
        })
    }

    #[cfg(not(feature = "rdf-12"))]
    fn direction_name(&self) -> Option<&'static str> {
        None
    }
}
