//! Store identities for the blank nodes of a document.

use std::borrow::Cow;
use std::hash::{BuildHasher, RandomState};

use oxrdf::BlankNode;

/// Gives the blank nodes of one document their identity in the store.
#[derive(Debug)]
pub(super) struct BlankNodes {
    /// Fresh for each document, so its identities occur nowhere else. A node
    /// keeps its identity without a table of the labels seen.
    keys: [RandomState; 2],
    /// Whether nodes that the document names keep that name.
    keep_labels: bool,
}

impl BlankNodes {
    pub(super) fn new(keep_labels: bool) -> Self {
        Self {
            keys: [RandomState::new(), RandomState::new()],
            keep_labels,
        }
    }

    /// The identity of the node that the codec calls `label`.
    ///
    /// `document_label` is what the document calls it, or `None` for a node
    /// that the syntax implies, such as `[ ]` in Turtle.
    pub(super) fn identity<'a>(
        &self,
        label: &str,
        document_label: impl FnOnce() -> Option<Cow<'a, str>>,
    ) -> BlankNode {
        if self.keep_labels
            && let Some(name) = document_label()
        {
            return BlankNode::new_unchecked(name);
        }
        let [high, low] = &self.keys;
        let id = (u128::from(high.hash_one(label)) << 64) | u128::from(low.hash_one(label));
        // The identifier is written in hexadecimal. Starting it with a letter,
        // as the store's own identifiers do, makes it a valid XML name too.
        BlankNode::new_from_unique_id((id >> 4) | (0xa << 124))
    }
}
