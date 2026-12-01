//! What the fork store serves, for its store description.
#[cfg(feature = "rdf-12")]
use store_facade_model::vocabulary::RDF12_TERMS;
use store_facade_model::vocabulary::{
    CapabilityTerm, EXACT_LITERAL_PRESERVATION, NAMED_GRAPHS, SPARQL11_QUERY, SPARQL11_UPDATE,
    TRANSACTIONS,
};

use super::ForkStore;
use crate::DescribedStore;

/// The capabilities of this build of the fork store.
///
/// Exact literal preservation is ADR 0006; transactions are the journaled
/// writers; RDF 1.2 terms exist only with the `rdf-12` storage encoding.
const CAPABILITIES: &[CapabilityTerm] = &[
    SPARQL11_QUERY,
    SPARQL11_UPDATE,
    EXACT_LITERAL_PRESERVATION,
    TRANSACTIONS,
    NAMED_GRAPHS,
    #[cfg(feature = "rdf-12")]
    RDF12_TERMS,
];

impl DescribedStore for ForkStore {
    fn capabilities(&self) -> &'static [CapabilityTerm] {
        CAPABILITIES
    }
}
