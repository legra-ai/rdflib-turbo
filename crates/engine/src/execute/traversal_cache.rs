//! Per-call traversal memos, each bounded on its own.
//!
//! A memo that fills up clears only itself: filling the path-value memo must
//! not evict class memberships, which are few and reused by every focus node.

use std::collections::HashMap;
use std::hash::Hash;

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

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn terms(&self) -> usize {
        self.terms
    }
}
