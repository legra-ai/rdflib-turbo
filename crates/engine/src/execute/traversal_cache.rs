//! Per-call traversal memos, each bounded on its own.
//!
//! A memo that fills up clears only itself: filling the path-value memo must
//! not evict class memberships, which are few and reused by every focus node.

use std::collections::HashMap;
use std::hash::Hash;

use oxigraph::model::Term;

use crate::path::Path;

/// The most entries and terms one memo may retain.
#[derive(Clone, Copy)]
pub(super) struct CacheLimits {
    entries: usize,
    terms: usize,
}

impl CacheLimits {
    pub(super) const fn new(entries: usize, terms: usize) -> Self {
        Self { entries, terms }
    }
}

/// A memo that clears itself, and nothing else, once it reaches its limits.
pub(super) struct BoundedCache<K, V> {
    // bounded: at most `limits.entries` entries holding `limits.terms` terms.
    entries: HashMap<K, V>,
    terms: usize,
    limits: CacheLimits,
}

impl<K: Eq + Hash, V> BoundedCache<K, V> {
    pub(super) fn new(limits: CacheLimits) -> Self {
        Self {
            entries: HashMap::new(),
            terms: 0,
            limits,
        }
    }

    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key)
    }

    /// Retain `value`, weighing `terms`; a value heavier than the limit is not kept.
    pub(super) fn insert(&mut self, key: K, value: V, terms: usize) -> bool {
        if terms > self.limits.terms {
            return false;
        }
        if self.entries.len() >= self.limits.entries || self.terms + terms > self.limits.terms {
            self.clear();
        }
        self.terms += terms;
        self.entries.insert(key, value);
        true
    }

    pub(super) fn clear(&mut self) {
        self.terms = 0;
        self.entries.clear();
    }
}

/// Path values per (path, focus), looked up without cloning either key.
pub(super) struct PathValues {
    // bounded: at most `limits.entries` (path, focus) entries of `limits.terms` terms.
    by_path: HashMap<Path, HashMap<Term, Vec<Term>>>,
    entries: usize,
    terms: usize,
    limits: CacheLimits,
}

impl PathValues {
    pub(super) fn new(limits: CacheLimits) -> Self {
        Self {
            by_path: HashMap::new(),
            entries: 0,
            terms: 0,
            limits,
        }
    }

    pub(super) fn get(&self, path: &Path, focus: &Term) -> Option<&Vec<Term>> {
        // A focus node can be one of its own values, so its spelling matters.
        let (known, values) = self.by_path.get(path)?.get_key_value(focus)?;
        known
            .as_ref()
            .same_spelling(focus.as_ref())
            .then_some(values)
    }

    /// Retain `values`; values heavier than the term limit are not kept.
    pub(super) fn insert(&mut self, path: &Path, focus: &Term, values: Vec<Term>) -> bool {
        if values.len() > self.limits.terms {
            return false;
        }
        if self.entries >= self.limits.entries || self.terms + values.len() > self.limits.terms {
            self.clear();
        }
        self.terms += values.len();
        self.entries += 1;
        if let Some(foci) = self.by_path.get_mut(path) {
            // `insert` alone would keep a key with another spelling of the term.
            foci.remove(focus);
            foci.insert(focus.clone(), values);
        } else {
            self.by_path
                .insert(path.clone(), HashMap::from([(focus.clone(), values)]));
        }
        true
    }

    pub(super) fn clear(&mut self) {
        self.by_path.clear();
        self.entries = 0;
        self.terms = 0;
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries
    }

    #[cfg(test)]
    pub(super) fn terms(&self) -> usize {
        self.terms
    }
}
