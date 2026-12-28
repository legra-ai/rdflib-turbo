//! The row for which an EXISTS is evaluated, as far as its patterns need it.
//!
//! EXISTS puts the values of that row into its pattern (SPARQL 1.1, 18.6). A path of length
//! zero finds such a value like a term that the query names, also when no graph has it. It
//! must not find a value like that which only a join inside the EXISTS gives. A subquery
//! hides the row from its conditions, but not from its triple patterns and paths.

use oxrdf::Variable;
use std::cell::{Ref, RefCell};
use std::rc::Rc;

pub(crate) struct OuterRow<T> {
    /// The variables that patterns ask for, in the order of `values`.
    variables: Rc<RefCell<Vec<Variable>>>,
    values: Rc<RefCell<Vec<Option<T>>>>,
}

impl<T: Clone> OuterRow<T> {
    /// Access to the values of these variables in every row to come.
    pub(crate) fn values_of<'a>(
        &self,
        variables: impl Iterator<Item = &'a Variable>,
    ) -> OuterValues<T> {
        let mut known = self.variables.borrow_mut();
        OuterValues {
            positions: variables
                .map(|variable| {
                    known
                        .iter()
                        .position(|name| name == variable)
                        .unwrap_or_else(|| {
                            known.push(variable.clone());
                            known.len() - 1
                        })
                })
                .collect(),
            values: Rc::clone(&self.values),
        }
    }

    pub(crate) fn variables(&self) -> Ref<'_, Vec<Variable>> {
        self.variables.borrow()
    }

    /// Starts the evaluation for a row, given by its values for `variables`.
    pub(crate) fn enter(&self, row: impl Iterator<Item = Option<T>>) {
        let mut values = self.values.borrow_mut();
        values.clear();
        values.extend(row);
    }
}

impl<T> Clone for OuterRow<T> {
    fn clone(&self) -> Self {
        Self {
            variables: Rc::clone(&self.variables),
            values: Rc::clone(&self.values),
        }
    }
}

impl<T> Default for OuterRow<T> {
    fn default() -> Self {
        Self {
            variables: Rc::default(),
            values: Rc::default(),
        }
    }
}

/// The values that an outer row gives to some variables.
pub(crate) struct OuterValues<T> {
    positions: Rc<[usize]>,
    values: Rc<RefCell<Vec<Option<T>>>>,
}

impl<T> Clone for OuterValues<T> {
    fn clone(&self) -> Self {
        Self {
            positions: Rc::clone(&self.positions),
            values: Rc::clone(&self.values),
        }
    }
}

impl<T> OuterValues<T> {
    /// Does the current row have a value for the variable at this place in the list?
    pub(crate) fn has(&self, place: usize) -> bool {
        self.positions
            .get(place)
            .and_then(|position| self.values.borrow().get(*position).map(Option::is_some))
            .unwrap_or(false)
    }
}

impl<T: Clone> OuterValues<T> {
    /// The value of the current row for the variable at this place in the list.
    pub(crate) fn value(&self, place: usize) -> Option<T> {
        self.values
            .borrow()
            .get(*self.positions.get(place)?)?
            .clone()
    }
}

impl<T: Clone> OuterValues<T> {
    /// These values together with the terms that the query names.
    pub(crate) fn with(&self, named: &Rc<[T]>) -> Rc<[T]> {
        let values = self.values.borrow();
        let mut outer = self
            .positions
            .iter()
            .filter_map(|position| values.get(*position)?.clone())
            .peekable();
        if outer.peek().is_none() {
            return Rc::clone(named);
        }
        named.iter().cloned().chain(outer).collect()
    }
}
