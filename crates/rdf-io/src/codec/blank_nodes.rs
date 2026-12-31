//! Store identities for the blank nodes of a document.

use std::borrow::Cow;
use std::cell::Cell;
use std::hash::{BuildHasher, RandomState};

use oxrdf::BlankNode;

/// Gives the blank nodes of one document their identity in the store.
#[derive(Debug)]
pub(super) struct BlankNodes {
    /// Fresh for each document, so its identities occur nowhere else. A node
    /// keeps its identity without a table of the labels seen.
    keys: [RandomState; 2],
    /// The keys of a thread start at one random place and count from there, so in a forked
    /// child they repeat those of its parent. This number doesn't: the child's generator
    /// has a new seed.
    document: u128,
    /// Whether nodes that the document names keep that name.
    keep_labels: bool,
    /// The last two nodes that got an identity from `keys`, the latest first.
    ///
    /// A list mentions each of its nodes three times in a row, and next to at
    /// most one other node. An identity depends on the label and the keys only,
    /// so remembering it changes no result.
    recent: [Cell<Known>; 2],
}

/// A label and the number that its identity is made of.
#[derive(Clone, Copy, Debug, Default)]
struct Known {
    label: ShortLabel,
    id: u128,
}

/// A label that is cheap to copy and to compare. The empty one stands for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ShortLabel {
    /// The label, and zeros after it.
    bytes: [u8; Self::LIMIT],
    length: usize,
}

impl ShortLabel {
    /// The codecs number the nodes that have no name, so their labels are short.
    const LIMIT: usize = 24;

    fn new(label: &str) -> Option<Self> {
        let mut bytes = [0; Self::LIMIT];
        bytes
            .get_mut(..label.len())
            .filter(|bytes| !bytes.is_empty())?
            .copy_from_slice(label.as_bytes());
        Some(Self {
            bytes,
            length: label.len(),
        })
    }
}

impl BlankNodes {
    pub(super) fn new(keep_labels: bool) -> Self {
        Self {
            keys: [RandomState::new(), RandomState::new()],
            document: rand::random(),
            keep_labels,
            recent: Default::default(),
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
            return Self::named(&name);
        }
        self.unnamed(label)
    }

    fn named(name: &str) -> BlankNode {
        BlankNode::new_unchecked(name)
    }

    /// Kept apart, so that nodes with a name of their own do not pay for it.
    #[inline(never)]
    fn unnamed(&self, label: &str) -> BlankNode {
        let Some(short) = ShortLabel::new(label) else {
            return BlankNode::new_from_unique_id(self.hashed(label));
        };
        let [latest, earlier] = &self.recent;
        let mut known = latest.get();
        if known.label != short {
            let other = earlier.replace(known);
            known = if other.label == short {
                other
            } else {
                Known {
                    label: short,
                    id: self.hashed(label),
                }
            };
            latest.set(known);
        }
        BlankNode::new_from_unique_id(known.id)
    }

    fn hashed(&self, label: &str) -> u128 {
        let [high, low] = &self.keys;
        let hash = (u128::from(high.hash_one(label)) << 64) | u128::from(low.hash_one(label));
        let id = hash ^ self.document;
        // The identifier is written in hexadecimal. Starting it with a letter,
        // as the store's own identifiers do, makes it a valid XML name too.
        (id >> 4) | (0xa << 124)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The identity as it is without remembering anything.
    fn expected(nodes: &BlankNodes, label: &str) -> BlankNode {
        BlankNode::new_from_unique_id(nodes.hashed(label))
    }

    #[test]
    fn a_remembered_node_has_the_identity_of_its_label() {
        let nodes = BlankNodes::new(false);
        let long = "b".repeat(ShortLabel::LIMIT + 1);
        let short = &long[1..];
        // Every order in which these can follow each other: a prefix of another,
        // none, one that ends in a zero byte, the longest that is remembered and
        // one that is too long.
        let labels = ["b1", "b12", "", "b1\0", short, &long];
        for order in 0..6_usize.pow(6) {
            for place in 0..6 {
                let label = labels[order / 6_usize.pow(place) % 6];
                assert_eq!(nodes.unnamed(label), expected(&nodes, label), "{label}");
            }
        }
    }

    #[test]
    fn a_name_of_the_document_is_not_remembered_for_an_unnamed_node() {
        let nodes = BlankNodes::new(true);
        let named = || nodes.identity("b1", || Some(Cow::Borrowed("b1")));
        assert_eq!(named(), BlankNode::new_unchecked("b1"));
        assert_eq!(nodes.unnamed("b1"), expected(&nodes, "b1"));
        assert_eq!(named(), BlankNode::new_unchecked("b1"));
        assert_ne!(named(), nodes.unnamed("b1"));
    }

    #[test]
    fn the_same_keys_give_other_identities_in_another_document() {
        // As in a forked child, whose keys are those of its parent.
        let one = BlankNodes::new(false);
        let other = BlankNodes {
            keys: one.keys.clone(),
            ..BlankNodes::new(false)
        };
        assert_ne!(one.unnamed("b1"), other.unnamed("b1"));
    }

    #[test]
    fn documents_do_not_share_identities() {
        let [one, other] = [BlankNodes::new(false), BlankNodes::new(false)];
        for _ in 0..2 {
            assert_ne!(one.unnamed("b1"), other.unnamed("b1"));
        }
    }
}
