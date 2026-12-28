//! `BNODE("label")`: one blank node for each label in a row, and a new one in the next row
//! (SPARQL 1.1, section 17.4.2.9).

use md5::{Digest, Md5};
use oxrdf::{BlankNode, Term};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;

/// The labels that a chain of BIND or the expressions of one SELECT have used in a row.
// bounded: the labels in one row of a query.
#[derive(Clone, Default)]
pub struct RowLabels(Option<Rc<RefCell<FxHashMap<Term, BlankNode>>>>);

impl RowLabels {
    pub fn of_rows() -> Self {
        Self(Some(Rc::default()))
    }

    /// Only a literal is a label.
    pub fn blank_node(&self, label: Term) -> Option<BlankNode> {
        if !label.is_literal() {
            return None;
        }
        Some(if let Some(nodes) = &self.0 {
            nodes.borrow_mut().entry(label).or_default().clone()
        } else {
            // A filter or an order compares nodes, and does not return them.
            let digest = Md5::new().chain_update(label.to_string()).finalize();
            BlankNode::new_unchecked(format!("literal{}", hex::encode(digest)))
        })
    }

    pub fn next_row(&self) {
        if let Some(nodes) = &self.0 {
            nodes.borrow_mut().clear();
        }
    }
}
