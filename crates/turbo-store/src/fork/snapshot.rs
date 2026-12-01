//! A pinned committed version of the fork store.
use oxigraph::model::GeneralizedQuadRef;
use oxigraph::store::ReadSnapshot;

use super::LexicalRows;
use crate::{ExactScan, QuadPattern, StoreError};

/// A pinned MVCC version of a [`super::ForkStore`]; it outlives the store
/// handle and never blocks a writer.
pub struct ForkSnapshot(ReadSnapshot);

impl ForkSnapshot {
    pub(super) const fn new(snapshot: ReadSnapshot) -> Self {
        Self(snapshot)
    }
}

impl ExactScan for ForkSnapshot {
    type Rows<'view> = LexicalRows<'static>;

    fn scan(&self, pattern: QuadPattern<'_>) -> LexicalRows<'static> {
        let (subject, predicate, object, graph) = pattern.parts();
        LexicalRows::new(
            self.0
                .generalized_quads_for_pattern(subject, predicate, object, graph),
        )
    }

    fn contains(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool, StoreError> {
        Ok(self
            .0
            .generalized_quads_for_pattern(
                Some(quad.subject),
                Some(quad.predicate),
                Some(quad.object),
                Some(quad.graph_name),
            )
            .has_match()?)
    }
}
