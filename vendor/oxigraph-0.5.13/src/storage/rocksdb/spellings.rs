//! TURBO-PATCH: the spelling of language tags on disk.
//!
//! The keys have language tags in lower case. The value of an index entry was always
//! empty; it has the capitals of the statement, when there are any. An older release
//! doesn't look at the value, and reads such a database in lower case.
use super::{DEFAULT_CF, RocksDbStorage};
use crate::storage::binary_encoder::{WRITTEN_TERM_MAX_SIZE, write_gspo_quad, write_spo_quad};
use crate::storage::error::StorageError;
use crate::storage::numeric_encoder::EncodedQuad;
use crate::storage::rocksdb_wrapper::Db;
use crate::storage::spelling::SpelledTerms;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Present in a database that has had a tag with a capital. Without it, a tag in lower
/// case can be added without a look at what is there.
const CAPITALS_KEY: &[u8] = b"turbo-language-capitals";

/// Whether a database may have a tag with a capital.
#[derive(Clone)]
pub(super) struct HasCapitals {
    possible: Arc<AtomicBool>,
    /// Whether the mark is surely on disk. A transaction that is rolled back leaves
    /// `possible` without it.
    marked: Arc<AtomicBool>,
}

impl HasCapitals {
    pub(super) fn read(db: &Db) -> Result<Self, StorageError> {
        let found = db.contains_key(&db.column_family(DEFAULT_CF)?, CAPITALS_KEY)?;
        Ok(Self {
            possible: Arc::new(AtomicBool::new(found)),
            marked: Arc::new(AtomicBool::new(found)),
        })
    }

    fn get(&self) -> bool {
        self.possible.load(Ordering::Acquire)
    }

    /// Before the commit that may bring the first capital. It stays when that commit
    /// doesn't come, and then costs a few reads.
    fn set(&self) {
        self.possible.store(true, Ordering::Release);
    }

    /// Writes the mark at once, for a bulk load, which has no transaction.
    fn mark(&self, storage: &RocksDbStorage) -> Result<(), StorageError> {
        if !self.marked.load(Ordering::Acquire) {
            self.set();
            storage.db.insert(&storage.default_cf, CAPITALS_KEY, &[])?;
            self.marked.store(true, Ordering::Release);
        }
        Ok(())
    }
}

impl RocksDbStorage {
    /// Whether the statement may be there with another spelling, which must stay.
    fn may_be_respelled(&self, quad: &EncodedQuad, spelling: &[u8]) -> bool {
        quad.has_language() && (!spelling.is_empty() || self.has_capitals.get())
    }

    /// The key and the column family that tell whether a statement is there.
    fn presence(&self, quad: &EncodedQuad) -> (&super::ColumnFamily, Vec<u8>) {
        let mut key = Vec::with_capacity(4 * WRITTEN_TERM_MAX_SIZE);
        if quad.graph_name.is_default_graph() {
            write_spo_quad(&mut key, quad);
            (&self.dspo_cf, key)
        } else {
            write_gspo_quad(&mut key, quad);
            (&self.gspo_cf, key)
        }
    }

    /// The value for the index entries of a statement that a bulk load adds.
    pub(super) fn bulk_spelling(&self, quad: &EncodedQuad) -> Result<Vec<u8>, StorageError> {
        let spelling = quad.written_spelling();
        if self.may_be_respelled(quad, &spelling) {
            let (family, key) = self.presence(quad);
            if let Some(present) = self.db.get(family, &key)? {
                return Ok(present.to_vec());
            }
        }
        if !spelling.is_empty() {
            self.has_capitals.mark(self)?;
        }
        Ok(spelling)
    }
}

/// What a transaction has to remember to give each statement its spelling.
#[derive(Default)]
pub(super) struct Spellings {
    marked: bool,
    /// The first read that failed. An insertion can't return it, so the commit does.
    error: Option<StorageError>,
}

impl Spellings {
    /// The value for the index entries of a statement, and whether the mark for the
    /// first capital must be written.
    ///
    /// The caller always writes the entries: a wrong answer here could change a
    /// spelling, but never lose a statement.
    fn choose(
        &mut self,
        storage: &RocksDbStorage,
        quad: &EncodedQuad,
        present: impl FnOnce() -> Result<Option<Vec<u8>>, StorageError>,
    ) -> (Vec<u8>, bool) {
        let spelling = quad.written_spelling();
        if !storage.may_be_respelled(quad, &spelling) {
            return (spelling, false);
        }
        match present() {
            Ok(Some(present)) => return (present, false),
            Ok(None) => (),
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
        let first = !spelling.is_empty() && !self.marked;
        if first {
            self.marked = true;
            storage.has_capitals.set();
        }
        (spelling, first)
    }

    pub(super) fn result(self) -> Result<(), StorageError> {
        self.error.map_or(Ok(()), Err)
    }
}

/// The same for a write batch, which can't be read before it is committed.
#[derive(Default)]
pub(super) struct BatchSpellings {
    spellings: Spellings,
    // bounded: the statements with a language tag of one write batch, which has them too.
    // `None` is a statement that this batch removed.
    written: FxHashMap<EncodedQuad, Option<Vec<u8>>>,
    default_graph_cleared: bool,
    named_graphs_cleared: bool,
}

impl BatchSpellings {
    pub(super) fn remove(&mut self, quad: &EncodedQuad) {
        if quad.has_language() {
            self.written.insert(quad.clone(), None);
        }
    }

    pub(super) fn clear_default_graph(&mut self) {
        self.default_graph_cleared = true;
        self.written
            .retain(|quad, _| !quad.graph_name.is_default_graph());
    }

    pub(super) fn clear_named_graphs(&mut self) {
        self.named_graphs_cleared = true;
        self.written
            .retain(|quad, _| quad.graph_name.is_default_graph());
    }

    pub(super) fn result(self) -> Result<(), StorageError> {
        self.spellings.result()
    }
}

impl super::RocksDbStorageTransaction<'_> {
    /// The value for the index entries of a statement that is added.
    pub(super) fn spelling(&mut self, quad: &EncodedQuad) -> Vec<u8> {
        if !quad.has_language() {
            return Vec::new();
        }
        let storage = self.storage;
        let batch = &mut self.spellings;
        if let Some(Some(present)) = batch.written.get(quad) {
            return present.clone();
        }
        let gone = batch.written.contains_key(quad)
            || if quad.graph_name.is_default_graph() {
                batch.default_graph_cleared
            } else {
                batch.named_graphs_cleared
            };
        let (spelling, first) = batch.spellings.choose(storage, quad, || {
            if gone {
                return Ok(None);
            }
            let (family, key) = storage.presence(quad);
            Ok(storage.db.get(family, &key)?.map(|value| value.to_vec()))
        });
        batch.written.insert(quad.clone(), Some(spelling.clone()));
        if first {
            self.transaction
                .insert_empty(&storage.default_cf, CAPITALS_KEY);
        }
        spelling
    }
}

impl super::RocksDbStorageReadableTransaction<'_> {
    /// The value for the index entries of a statement that is added.
    pub(super) fn spelling(&mut self, quad: &EncodedQuad) -> Vec<u8> {
        if !quad.has_language() {
            return Vec::new();
        }
        let transaction = &self.transaction;
        let storage = self.storage;
        let (spelling, first) = self.spellings.choose(storage, quad, || {
            let (family, key) = storage.presence(quad);
            let present = transaction.reader().get(family, &key)?;
            Ok(present.map(|value| value.to_vec()))
        });
        if first {
            self.transaction
                .insert_empty(&storage.default_cf, CAPITALS_KEY);
        }
        spelling
    }
}
