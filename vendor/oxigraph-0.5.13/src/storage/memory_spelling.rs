//! TURBO-PATCH: statements that differ only in the case of a language tag.
//!
//! Such statements are equal, so a version of the store holds at most one of them, with
//! the spelling that came first. After its removal the other spelling may come: that is
//! a second node for an equal statement, because older snapshots still read the first.
use super::{Content, MemoryStorageTransaction, QuadListNode};
use crate::storage::numeric_encoder::EncodedQuad;
use crate::storage::spelling::SpelledTerms;
use std::sync::Arc;

impl Content {
    /// Whether a node of this statement is visible, in any spelling.
    pub(super) fn contains(
        &self,
        quad: &EncodedQuad,
        visible: impl Fn(&QuadListNode) -> bool,
    ) -> bool {
        self.quad_set.get(quad).is_some_and(|node| visible(&node))
            || (quad.has_language()
                && self
                    .respelled
                    .view(quad, |_, nodes| nodes.iter().any(|node| visible(node)))
                    .unwrap_or_default())
    }

    /// The nodes of this statement, one for each spelling that it has had.
    fn nodes(&self, quad: &EncodedQuad) -> Vec<Arc<QuadListNode>> {
        // bounded: one node for each spelling of one statement.
        let mut nodes = Vec::new();
        if let Some(node) = self.quad_set.get(quad) {
            nodes.push(Arc::clone(&node));
        }
        if quad.has_language() {
            self.respelled
                .view(quad, |_, others| nodes.extend(others.iter().cloned()));
        }
        nodes
    }

    /// Whether this very node belongs to the store.
    pub(super) fn owns(&self, node: &Arc<QuadListNode>) -> bool {
        self.nodes(&node.quad)
            .iter()
            .any(|owned| Arc::ptr_eq(owned, node))
    }

    pub(super) fn node_count(&self) -> usize {
        self.quad_set.len()
            + self
                .respelled
                .iter()
                .map(|nodes| nodes.value().len())
                .sum::<usize>()
    }

    /// Adds the first node of a statement or of another spelling of it.
    ///
    /// Inline, with one insertion for both cases: this runs for each new statement.
    #[inline]
    pub(super) fn add_node(&self, node: Arc<QuadListNode>) {
        let spelled = node.quad.has_language().then(|| Arc::clone(&node));
        if !self.quad_set.insert(node)
            && let Some(node) = spelled
        {
            self.add_respelled(node);
        }
    }

    /// The set keeps the node that it has, so another spelling goes beside it.
    #[cold]
    fn add_respelled(&self, node: Arc<QuadListNode>) {
        self.respelled
            .entry(node.quad.clone())
            .or_default()
            .push(node);
    }
}

impl MemoryStorageTransaction<'_> {
    /// The node of a statement that this transaction sees, in any spelling.
    pub(super) fn live_node(&self, quad: &EncodedQuad) -> Option<Arc<QuadListNode>> {
        self.storage
            .content
            .nodes(quad)
            .into_iter()
            .find(|node| self.sees(node))
    }

    /// The node that adding this statement uses again: the one that is there, whatever
    /// its spelling, or else an earlier one with this spelling.
    ///
    /// Inline, with one lookup in the usual case: this runs for each statement.
    #[inline]
    pub(super) fn node_to_add(&self, quad: &EncodedQuad) -> Option<Arc<QuadListNode>> {
        let first = Arc::clone(&*self.storage.content.quad_set.get(quad)?);
        if !quad.has_language() || self.sees(&first) {
            return Some(first);
        }
        self.respelled_node_to_add(first, quad)
    }

    /// The choice of [`Self::node_to_add`] when `first` is not visible.
    #[cold]
    fn respelled_node_to_add(
        &self,
        first: Arc<QuadListNode>,
        quad: &EncodedQuad,
    ) -> Option<Arc<QuadListNode>> {
        // bounded: one node for each spelling of one statement.
        let mut nodes = vec![first];
        self.storage
            .content
            .respelled
            .view(quad, |_, others| nodes.extend(others.iter().cloned()));
        nodes
            .iter()
            .find(|node| self.sees(node))
            .or_else(|| nodes.iter().find(|node| node.quad.same_spelling(quad)))
            .cloned()
    }

    fn sees(&self, node: &QuadListNode) -> bool {
        node.range.lock().contains(self.transaction_id)
    }
}
