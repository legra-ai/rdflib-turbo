//! Source order of a shape's several logical parameter values.
//!
//! Indexed storage yields terms in dictionary order, while pySHACL's default
//! messages list several `sh:not`/`sh:and`/`sh:or`/`sh:xone` values in RDFLib
//! insertion order. Only shapes declaring more than one value of the same
//! parameter need a witness; every other shapes graph retains nothing.

use std::collections::HashMap;

use oxigraph::model::*;

use crate::graph::SH;

const PARAMETERS: [&str; 4] = ["not", "and", "or", "xone"];

/// One shape's values of one logical parameter, in first-insertion order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Values {
    shape: Term,
    parameter: &'static str,
    terms: Vec<Term>,
}

/// Immutable order witness; equal witnesses render equal default messages.
///
/// The order of unrelated shapes never affects equality or hashing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LogicalOrder {
    // bounded: only shapes repeating a logical parameter within one shapes graph.
    values: Box<[Values]>,
}

impl LogicalOrder {
    /// Values of a repeated logical parameter, or None when order is irrelevant.
    pub(crate) fn get(&self, shape: &Term, parameter: &str) -> Option<&[Term]> {
        self.values
            .iter()
            .find(|values| values.parameter == parameter && values.shape == *shape)
            .map(|values| values.terms.as_slice())
    }
}

/// Collects the witness while a shapes source streams its quads in source order.
#[derive(Default)]
pub struct LogicalOrderBuilder {
    // bounded: logical parameter declarations of one shapes graph.
    values: HashMap<(Term, &'static str), Vec<Term>>,
}

impl LogicalOrderBuilder {
    /// Record one quad already known to belong to the logical default graph.
    pub fn observe(&mut self, subject: TermRef<'_>, predicate: TermRef<'_>, object: TermRef<'_>) {
        let TermRef::NamedNode(predicate) = predicate else {
            return;
        };
        let Some(name) = predicate.as_str().strip_prefix(SH) else {
            return;
        };
        let Some(parameter) = PARAMETERS.into_iter().find(|known| *known == name) else {
            return;
        };
        let terms = self
            .values
            .entry((subject.into_owned(), parameter))
            .or_default();
        if !terms.iter().any(|term| term.as_ref() == object) {
            terms.push(object.into_owned());
        }
    }

    /// Keep only repeated parameters, in an order independent of the source.
    pub fn finish(self) -> LogicalOrder {
        let mut values: Vec<_> = self
            .values
            .into_iter()
            .filter(|(_, terms)| terms.len() > 1)
            .map(|((shape, parameter), terms)| Values {
                shape,
                parameter,
                terms,
            })
            .collect();
        values.sort_by_cached_key(|values| (values.shape.to_string(), values.parameter));
        LogicalOrder {
            values: values.into_boxed_slice(),
        }
    }
}

#[cfg(test)]
#[path = "logical_order_tests.rs"]
mod tests;
