//! The outward description of a store, as a store-facade model value.
use store_facade_model::vocabulary::CapabilityTerm;
use store_facade_model::{StoreDescription, StoreDescriptionBuilder, StoreIri, StoreSlug};

/// A store that reports what it serves as a [`StoreDescription`].
///
/// The description names capabilities only, never the implementation behind
/// the store (store-facade decision 0001). It is outward-facing metadata and
/// never on a read or write path.
pub trait DescribedStore {
    /// Every capability this store serves; fixed per build.
    fn capabilities(&self) -> &'static [CapabilityTerm];

    /// A description builder for the store named `iri` and `slug`, holding
    /// its capabilities; the caller adds labels and builds it.
    fn description(&self, iri: StoreIri, slug: StoreSlug) -> StoreDescriptionBuilder {
        StoreDescription::builder(iri, slug).capabilities(self.capabilities().iter().copied())
    }
}
