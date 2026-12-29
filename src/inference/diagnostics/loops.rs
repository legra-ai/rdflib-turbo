//! Search for loops in lists: it reads rdf:rest of each cell, and no members.

use std::collections::HashMap;

use oxigraph::model::{NamedNode, Term};

use super::terms::objects;
use crate::graph::{RDF, iri};
use crate::inference::backend::Graph;
use crate::inference::diagnostic_datatypes::list_truthiness;
use crate::{Error, Result};

/// The error for a list with a loop.
pub(super) fn recursive(head: &Term) -> Error {
    Error::Invalid(format!(
        "List contains a recursive rdf:rest reference: {head}"
    ))
}

/// A cell with several rdf:rest values belongs to several lists. The search covers all
/// of them, so the order of the statements doesn't decide whether there is a loop.
pub(super) struct LoopSearch<'a, G> {
    data: &'a G,
    rest: NamedNode,
    integer_limit: usize,
}

impl<'a, G: Graph> LoopSearch<'a, G> {
    pub fn new(data: &'a G, integer_limit: usize) -> Self {
        Self {
            data,
            rest: iri(RDF, "rest"),
            integer_limit,
        }
    }

    /// Stop with an error that names this list when it has a loop.
    pub fn reject(&self, head: &Term) -> Result<()> {
        let found = match self.follow(head)? {
            Walk::Ends => false,
            Walk::Loops => true,
            Walk::Branches => Reached::default().loop_behind(self, head.clone())?,
        };
        if found {
            return Err(recursive(head));
        }
        Ok(())
    }

    /// Walk an ordinary list without keeping its cells, as it can be very long.
    fn follow(&self, head: &Term) -> Result<Walk> {
        // Compare with one earlier cell, and move that cell up at each power of two.
        let mut anchor = head.clone();
        let mut power = 1_usize;
        let mut distance = 0;
        let mut current = head.clone();
        loop {
            let mut after = self.after(&current);
            let Some(next) = after.next().transpose()? else {
                return Ok(Walk::Ends);
            };
            if let Some(other) = after.next().transpose()?
                && other != next
            {
                return Ok(Walk::Branches);
            }
            drop(after);
            if next == anchor {
                return Ok(Walk::Loops);
            }
            distance += 1;
            if distance == power {
                anchor = next.clone();
                power = power.saturating_mul(2);
                distance = 0;
            }
            current = next;
        }
    }

    /// The cells after this one; a falsy node ends a list, as in owlrl.
    fn after<'b>(&'b self, node: &'b Term) -> impl Iterator<Item = Result<Term>> + 'b {
        let read = list_truthiness::truthy(node, self.integer_limit);
        read.then(|| objects(self.data, node, &self.rest))
            .into_iter()
            .flatten()
    }
}

enum Walk {
    Ends,
    Loops,
    Branches,
}

enum Step {
    Enter(Term),
    Leave(Term),
}

/// The cells that searches have reached; true while the search is still behind the cell.
///
/// It holds the cells of one branching list, or the cells behind the statements that one
/// round added. Each cell is read once, however many statements lead to it.
#[derive(Default)]
pub(super) struct Reached(HashMap<Term, bool>);

impl Reached {
    /// Whether a loop starts behind this cell, unless an earlier call has reached it.
    pub fn loop_behind(&mut self, search: &LoopSearch<'_, impl Graph>, cell: Term) -> Result<bool> {
        let mut steps = vec![Step::Enter(cell)];
        while let Some(step) = steps.pop() {
            let node = match step {
                Step::Enter(node) => node,
                Step::Leave(node) => {
                    self.0.insert(node, false);
                    continue;
                }
            };
            match self.0.get(&node) {
                Some(true) => return Ok(true),
                Some(false) => continue,
                None => {}
            }
            steps.push(Step::Leave(node.clone()));
            for next in search.after(&node) {
                steps.push(Step::Enter(next?));
            }
            self.0.insert(node, true);
        }
        Ok(false)
    }
}
