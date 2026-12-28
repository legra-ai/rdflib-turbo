//! The row for which an EXISTS is evaluated, as far as its paths need it.
//!
//! EXISTS puts the values of that row into its pattern (SPARQL 1.1, 18.6). A path of length
//! zero finds such a value like a term that the query names, also when no graph has it. It
//! must not find a value like that which only a join inside the EXISTS gives.

use oxrdf::Variable;
use std::cell::{Ref, RefCell};
use std::rc::Rc;

pub(crate) struct OuterRow<T> {
    /// The variables at the ends of paths, in the order of `values`.
    variables: Rc<RefCell<Vec<Variable>>>,
    values: Rc<RefCell<Vec<Option<T>>>>,
    /// The variables that the subqueries around this pattern return.
    visible: Option<Rc<[Variable]>>,
}

impl<T: Clone> OuterRow<T> {
    /// The same row as a subquery sees it that returns these variables.
    pub(crate) fn within(&self, returned: &[Variable]) -> Self {
        Self {
            visible: Some(
                returned
                    .iter()
                    .filter(|variable| self.sees(variable))
                    .cloned()
                    .collect(),
            ),
            ..self.clone()
        }
    }

    /// Access to the values of these variables in every row to come.
    pub(crate) fn values_of<'a>(
        &self,
        variables: impl Iterator<Item = &'a Variable>,
    ) -> OuterValues<T> {
        let mut known = self.variables.borrow_mut();
        OuterValues {
            positions: variables
                .filter(|variable| self.sees(variable))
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

    fn sees(&self, variable: &Variable) -> bool {
        self.visible
            .as_ref()
            .is_none_or(|visible| visible.contains(variable))
    }
}

impl<T> Clone for OuterRow<T> {
    fn clone(&self) -> Self {
        Self {
            variables: Rc::clone(&self.variables),
            values: Rc::clone(&self.values),
            visible: self.visible.clone(),
        }
    }
}

impl<T> Default for OuterRow<T> {
    fn default() -> Self {
        Self {
            variables: Rc::default(),
            values: Rc::default(),
            visible: None,
        }
    }
}

/// The values that an outer row gives to the ends of one path.
pub(crate) struct OuterValues<T> {
    positions: Vec<usize>,
    values: Rc<RefCell<Vec<Option<T>>>>,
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
