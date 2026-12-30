//! Lists with every value of each cell, as LIST in OWL 2 RL matches them.
//!
//! A cell can have several values of rdf:first or rdf:rest, for example after an
//! owl:sameAs statement. Then it belongs to several lists: each choice of one value per
//! cell on a path is one. Their number can double with every cell, so nothing here
//! lists them: a search visits each cell once.

use std::collections::HashMap;

use oxigraph::model::Term;

use super::loops::recursive;
use super::terms::objects;
use crate::Result;
use crate::graph::{RDF, iri};
use crate::inference::backend::Graph;
use crate::inference::diagnostic_datatypes::list_truthiness;

pub(in crate::inference) struct Cell {
    pub node: Term,
    /// The alternatives for the member of this cell.
    pub values: Vec<Term>,
    /// The cells after this one, by index; an index is above that of this cell.
    rests: Vec<usize>,
    /// Whether rdf:nil comes directly after this cell.
    ends: bool,
    /// Whether this cell and the cells on some path from it to rdf:nil have a value.
    whole: bool,
}

/// The cells that one head reaches, with the head first.
pub(in crate::inference) struct RdfList {
    // Schema-sized: the cells of one list, for the time that one rule reads it.
    cells: Vec<Cell>,
    branches: bool,
}

enum Step {
    Enter(Term),
    Leave(Term, Vec<Term>, Vec<Term>),
}

impl RdfList {
    /// Read a list; a loop is an error that names it.
    pub fn read(data: &impl Graph, head: &Term, integer_limit: usize) -> Result<Self> {
        let first = iri(RDF, "first");
        let rest = iri(RDF, "rest");
        let nil: Term = iri(RDF, "nil").into();
        // The position of each cell from the end; none while the search is behind it.
        let mut seen: HashMap<Term, Option<usize>> = HashMap::new();
        let mut cells: Vec<Cell> = Vec::new();
        let mut steps = vec![Step::Enter(head.clone())];
        while let Some(step) = steps.pop() {
            match step {
                Step::Enter(node) => {
                    match seen.get(&node) {
                        Some(None) => return Err(recursive(head)),
                        Some(Some(_)) => continue,
                        None => {}
                    }
                    // A falsy node ends a list, as in owlrl.
                    if !list_truthiness::truthy(&node, integer_limit) {
                        continue;
                    }
                    let mut values = objects(data, &node, &first).collect::<Result<Vec<_>>>()?;
                    // A message names the first values that contradict, in any store order.
                    if values.len() > 1 {
                        values.sort_by_cached_key(ToString::to_string);
                    }
                    let nexts = objects(data, &node, &rest).collect::<Result<Vec<_>>>()?;
                    if values.is_empty() && nexts.is_empty() {
                        continue;
                    }
                    seen.insert(node.clone(), None);
                    // Popped in the order of the statements.
                    let enter: Vec<_> = nexts.iter().rev().cloned().map(Step::Enter).collect();
                    steps.push(Step::Leave(node, values, nexts));
                    steps.extend(enter);
                }
                Step::Leave(node, values, nexts) => {
                    let ends = nexts.contains(&nil);
                    let rests: Vec<_> = nexts
                        .iter()
                        .filter_map(|next| seen.get(next).copied().flatten())
                        .collect();
                    let whole =
                        !values.is_empty() && (ends || rests.iter().any(|rest| cells[*rest].whole));
                    seen.insert(node.clone(), Some(cells.len()));
                    cells.push(Cell {
                        node,
                        values,
                        rests,
                        ends,
                        whole,
                    });
                }
            }
        }
        Ok(Self::from_end(cells))
    }

    fn from_end(mut cells: Vec<Cell>) -> Self {
        cells.reverse();
        let last = cells.len().saturating_sub(1);
        let mut branches = false;
        for cell in &mut cells {
            branches |= cell.rests.len() > 1;
            for rest in &mut cell.rests {
                *rest = last - *rest;
            }
        }
        Self { cells, branches }
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The first cell when the list is complete: every cell on some path to rdf:nil has
    /// a value. A rule that needs all members can't use another list.
    pub fn complete(&self) -> Option<&Cell> {
        self.cells.first().filter(|head| head.whole)
    }

    /// Whether a search for one complete list has several ways to go.
    pub fn has_alternatives(&self) -> bool {
        self.branches || self.cells.iter().any(|cell| cell.values.len() > 1)
    }

    /// The cells after this one that lead to rdf:nil, for a rule that needs all members.
    pub fn next<'a>(&'a self, cell: &'a Cell) -> impl Iterator<Item = usize> + 'a {
        cell.rests
            .iter()
            .copied()
            .filter(|rest| self.cells[*rest].whole)
    }

    /// Whether one of the complete lists has only accepted cells after the first.
    pub fn accepts_rest(&self, mut accept: impl FnMut(&Cell) -> Result<bool>) -> Result<bool> {
        let Some(head) = self.complete() else {
            return Ok(false);
        };
        if head.ends {
            return Ok(true);
        }
        if !self.branches {
            // Without another way to go, no cell needs a mark.
            for cell in &self.cells[1..] {
                if !accept(cell)? {
                    return Ok(false);
                }
                if cell.ends {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        // One mark per cell, so alternatives add up and don't multiply.
        let mut seen = vec![false; self.cells.len()];
        let mut pending: Vec<_> = self.next(head).collect();
        while let Some(index) = pending.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let cell = &self.cells[index];
            if !accept(cell)? {
                continue;
            }
            if cell.ends {
                return Ok(true);
            }
            pending.extend(self.next(cell));
        }
        Ok(false)
    }

    /// Every cell that comes after this one in some list, also an incomplete one.
    pub fn after(&self, index: usize) -> Box<dyn Iterator<Item = &Cell> + '_> {
        if !self.branches {
            return Box::new(self.cells[index + 1..].iter());
        }
        let mut seen = vec![false; self.cells.len()];
        let mut pending = self.cells[index].rests.clone();
        while let Some(index) = pending.pop() {
            if !std::mem::replace(&mut seen[index], true) {
                pending.extend(&self.cells[index].rests);
            }
        }
        Box::new(
            self.cells
                .iter()
                .zip(seen)
                .filter_map(|(cell, seen)| seen.then_some(cell)),
        )
    }
}

impl Cell {
    pub fn ends(&self) -> bool {
        self.ends
    }
}
