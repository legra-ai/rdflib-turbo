//! A pending fork transaction that captures exactly its committed changes.
use oxigraph::model::GeneralizedQuadRef;
use oxigraph::store::{CommittedChanges, Transaction};

use super::LexicalRows;
use crate::{CommittedJournal, ExactScan, QuadPattern, StagedJournal, StoreError};

/// A pending writer on a [`super::ForkStore`]; scans see its staged writes.
pub struct ForkJournal<'store>(Transaction<'store>);

impl<'store> ForkJournal<'store> {
    pub(super) const fn new(transaction: Transaction<'store>) -> Self {
        Self(transaction)
    }
}

impl ExactScan for ForkJournal<'_> {
    type Rows<'view>
        = LexicalRows<'view>
    where
        Self: 'view;

    fn scan(&self, pattern: QuadPattern<'_>) -> LexicalRows<'_> {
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

impl StagedJournal for ForkJournal<'_> {
    type Committed = ForkChanges;

    fn stage_insert(&mut self, quad: GeneralizedQuadRef<'_>) {
        self.0.insert_generalized(quad);
    }

    fn stage_remove(&mut self, quad: GeneralizedQuadRef<'_>) {
        self.0.remove_generalized(quad);
    }

    fn commit(self) -> Result<ForkChanges, StoreError> {
        Ok(ForkChanges(self.0.commit_with_changes()?))
    }
}

/// The changes a [`ForkJournal`] published, pinned to the committed version.
pub struct ForkChanges(CommittedChanges);

impl CommittedJournal for ForkChanges {
    type Changes = LexicalRows<'static>;

    fn into_changes(self) -> (LexicalRows<'static>, LexicalRows<'static>) {
        let (added, removed) = self.0.into_parts();
        (LexicalRows::new(added), LexicalRows::new(removed))
    }
}
