//! The native copy of an RDFLib graph, held in the native store layout.
//!
//! A native rdflib-turbo graph is validated from an oxigraph memory store; a
//! copy of an RDFLib graph is built into the same layout, so validating the
//! copy reads the same indexes as validating a native graph does.
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::oxigraph::store::{ReadSnapshot, Store, Transaction};
use pyshacl_turbo_engine::{Error, Result};

/// One immutable copy: its store and the committed version validation reads.
pub(crate) struct InputCopy {
    store: Store,
    snapshot: ReadSnapshot,
}

impl InputCopy {
    /// The committed version every read of this copy sees.
    pub(crate) fn read(&self) -> &ReadSnapshot {
        &self.snapshot
    }

    /// Whether the copy holds `quad`.
    pub(crate) fn contains(&self, quad: QuadRef<'_>) -> Result<bool> {
        self.store
            .contains_generalized(quad)
            .map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
    }

    /// Every quad of the copy, streamed.
    pub(crate) fn quads(&self) -> impl Iterator<Item = Result<Quad>> + '_ {
        self.snapshot
            .quads_for_pattern(None, None, None, None)
            .map(|quad| {
                quad.map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
            })
    }
}

/// Builds one copy in a single write transaction.
pub(super) struct InputCopyBuilder {
    store: Store,
}

impl InputCopyBuilder {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            store: Store::new().map_err(|error| Error::Runtime(error.to_string()))?,
        })
    }

    /// The write transaction the copied rows are inserted into.
    pub(super) fn transaction(&self) -> Result<Transaction<'_>> {
        self.store
            .start_transaction()
            .map_err(|error| Error::Runtime(error.to_string()))
    }

    /// Freeze the copy once its transaction has committed.
    pub(super) fn finish(self) -> InputCopy {
        let snapshot = self.store.read_snapshot();
        InputCopy {
            store: self.store,
            snapshot,
        }
    }
}

#[cfg(test)]
#[path = "copy_tests.rs"]
mod tests;
