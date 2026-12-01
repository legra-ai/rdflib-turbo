//! Journaled staging: pending writes whose committed changes are returned.
use borrow_or_share::Bos;
use oxigraph::model::GeneralizedQuadRef;
use oxigraph::store::LexicalQuad;
use rdf_structural_model::GeneralizedQuad;

use super::ExactScan;
use crate::{ExactPayload, StoreError, TermBridge};

/// A store that stages writes in a journal (ADR 0005, 0035).
pub trait JournaledStaging {
    /// The pending journal, exclusive to one writer.
    type Journal<'store>: StagedJournal
    where
        Self: 'store;

    /// Begin a journal that records exactly the changes it commits.
    ///
    /// # Errors
    /// [`StoreError::Storage`] when no writer can start, or when this store
    /// cannot capture its changes.
    fn begin_journal(&self) -> Result<Self::Journal<'_>, StoreError>;
}

/// Pending writes, readable before commit (read-your-writes).
pub trait StagedJournal: ExactScan + Sized {
    /// The committed changes.
    type Committed: CommittedJournal;

    /// Stage an insertion of exactly `quad`.
    fn stage_insert(&mut self, quad: GeneralizedQuadRef<'_>);

    /// Stage a removal of exactly `quad`.
    fn stage_remove(&mut self, quad: GeneralizedQuadRef<'_>);

    /// Publish the staged writes atomically and return what actually changed.
    ///
    /// # Errors
    /// [`StoreError::Storage`] when the commit fails; nothing is published.
    fn commit(self) -> Result<Self::Committed, StoreError>;

    /// Stage the insertion of a model quad, converted exactly.
    ///
    /// # Errors
    /// [`StoreError::Bridge`] when the quad has no storage form; nothing is staged.
    fn stage_model_insert<Text, Extension>(
        &mut self,
        bridge: &TermBridge,
        quad: &GeneralizedQuad<Text, Extension>,
    ) -> Result<(), StoreError>
    where
        Text: Bos<str> + AsRef<str>,
        Extension: ExactPayload,
    {
        let quad = bridge.storage_quad(quad)?;
        self.stage_insert(quad.as_ref());
        Ok(())
    }

    /// Stage the removal of a model quad, converted exactly.
    ///
    /// # Errors
    /// [`StoreError::Bridge`] when the quad has no storage form; nothing is staged.
    fn stage_model_remove<Text, Extension>(
        &mut self,
        bridge: &TermBridge,
        quad: &GeneralizedQuad<Text, Extension>,
    ) -> Result<(), StoreError>
    where
        Text: Bos<str> + AsRef<str>,
        Extension: ExactPayload,
    {
        let quad = bridge.storage_quad(quad)?;
        self.stage_remove(quad.as_ref());
        Ok(())
    }
}

/// The changes one journal published, streamed from the committed version.
pub trait CommittedJournal {
    /// A stream of changed rows.
    type Changes: Iterator<Item = Result<LexicalQuad, StoreError>>;

    /// The quads that were added and those that were removed; quads that
    /// were already present, or absent, are in neither stream.
    fn into_changes(self) -> (Self::Changes, Self::Changes);
}
