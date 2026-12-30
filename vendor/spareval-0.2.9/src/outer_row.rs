//! The row for which an EXISTS is evaluated, as far as its patterns need it.
//!
//! EXISTS puts the values of that row into its pattern (SPARQL 1.1, 18.6). A path of length
//! zero finds such a value like a term that the query names, also when no graph has it. It
//! must not find a value like that which only a join inside the EXISTS gives.
//!
//! A subquery only starts with the values of the variables that it returns. Inside EXISTS it
//! needs the other values of the outer row too, because 18.6 replaces every occurrence of a
//! variable. Its patterns and expressions get those here, and only where they use the variable: a
//! value in every row of the subquery would count as shared in MINUS. If RDFLib's answer is asked
//! for, conditions do not see them.

use crate::eval::InternalTuple;
use oxrdf::Variable;
use std::cell::{Ref, RefCell};
use std::rc::Rc;

pub(crate) struct OuterRow<T> {
    /// The variables that patterns ask for, in the order of `values`.
    variables: Rc<RefCell<Vec<Variable>>>,
    values: Rc<RefCell<Vec<Option<T>>>>,
    /// While a subquery is prepared: the variables that it and every subquery around it return.
    returned: Rc<RefCell<Option<Rc<[Variable]>>>>,
}

impl<T: Clone> OuterRow<T> {
    /// The row for an EXISTS inside a pattern that is prepared for the row `around`.
    pub(crate) fn inside(around: Option<&Self>) -> Self {
        Self {
            returned: Rc::new(RefCell::new(
                around.and_then(|row| row.returned.borrow().clone()),
            )),
            ..Self::default()
        }
    }

    /// Notes that the patterns to come are in a subquery that returns `variables`. Gives what
    /// `leave_subquery` puts back.
    pub(crate) fn enter_subquery(&self, variables: &[Variable]) -> Option<Rc<[Variable]>> {
        let mut returned = self.returned.borrow_mut();
        let inside = variables
            .iter()
            .filter(|name| returned.as_ref().is_none_or(|names| names.contains(name)))
            .cloned()
            .collect(); // bounded: the variables of one query.
        returned.replace(inside)
    }

    /// Notes that the expressions to come see `keys` of a group. Gives what `leave_subquery` puts
    /// back.
    pub(crate) fn enter_groups(&self, keys: &[Variable]) -> Option<Rc<[Variable]>> {
        let mut returned = self.returned.borrow_mut();
        let around = returned.clone();
        if let Some(names) = &around
            && !keys.is_empty()
        {
            *returned = Some(names.iter().chain(keys).cloned().collect()); // bounded: the variables of one query.
        }
        around
    }

    pub(crate) fn leave_subquery(&self, around: Option<Rc<[Variable]>>) {
        *self.returned.borrow_mut() = around;
    }

    /// Whether the subquery that is prepared does not get this variable by returning it.
    pub(crate) fn hides(&self, variable: &Variable) -> bool {
        self.returned
            .borrow()
            .as_ref()
            .is_some_and(|names| !names.contains(variable))
    }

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
            returned: Rc::clone(&self.returned),
        }
    }
}

impl<T> Default for OuterRow<T> {
    fn default() -> Self {
        Self {
            variables: Rc::default(),
            values: Rc::default(),
            returned: Rc::default(),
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

impl<T: Clone> OuterValues<T> {
    /// The value for the variable at this place in `values_of`.
    pub(crate) fn value(&self, place: usize) -> Option<T> {
        self.values.borrow().get(self.positions[place])?.clone()
    }

    pub(crate) fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether the outer row has a value for every variable that has one in `row`, whose columns
    /// are in the order of `values_of`.
    pub(crate) fn cover(&self, row: &InternalTuple<T>) -> bool {
        (0..row.capacity()).all(|column| {
            !row.contains(column) || column < self.len() && self.value(column).is_some()
        })
    }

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
