//! The adapter over the vendored exact-term store.
use oxigraph::model::GeneralizedQuadRef;
use oxigraph::store::Store;

use super::{ForkJournal, ForkSnapshot, LexicalRows};
use crate::{ExactScan, JournaledStaging, PinnedSnapshots, QuadPattern, StoreError};

/// `turbo-store` over the vendored Oxigraph fork, the only implementation.
///
/// Scans on the store itself read the latest committed version; pin a
/// [`ForkSnapshot`] to read one version consistently across scans.
#[derive(Clone)]
pub struct ForkStore(Store);

impl ForkStore {
    /// Adapt an existing store; the store is shared, not copied.
    #[must_use]
    pub const fn new(store: Store) -> Self {
        Self(store)
    }

    /// The adapted store, for operations outside these traits.
    #[must_use]
    pub const fn store(&self) -> &Store {
        &self.0
    }
}

impl ExactScan for ForkStore {
    type Rows<'view> = LexicalRows<'static>;

    fn scan(&self, pattern: QuadPattern<'_>) -> LexicalRows<'static> {
        let (subject, predicate, object, graph) = pattern.parts();
        LexicalRows::new(
            self.0
                .generalized_quads_for_pattern(subject, predicate, object, graph),
        )
    }

    fn contains(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool, StoreError> {
        Ok(self.0.contains_generalized(quad)?)
    }
}

impl PinnedSnapshots for ForkStore {
    type Snapshot = ForkSnapshot;

    fn pin_snapshot(&self) -> ForkSnapshot {
        ForkSnapshot::new(self.0.read_snapshot())
    }
}

impl JournaledStaging for ForkStore {
    type Journal<'store> = ForkJournal<'store>;

    fn begin_journal(&self) -> Result<ForkJournal<'_>, StoreError> {
        let mut transaction = self.0.start_transaction()?;
        transaction.begin_memory_changes()?;
        Ok(ForkJournal::new(transaction))
    }
}
