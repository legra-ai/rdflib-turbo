//! What is sure about the solutions of a part of a statement, wherever it stands.
//!
//! A service is asked for the values that other parts give. The engine joins as RDFLib does:
//! values from outside a part reach into it. A part with an OPTIONAL, a MINUS or a limit can
//! then have solutions that it does not have by itself, and an endpoint that is not asked for
//! them would take them away. So a part either has the same solutions everywhere, or we take
//! a wider pattern in its place. The join decides in the end.

use std::collections::{BTreeMap, BTreeSet};

use oxigraph::model::Variable;
use spargebra::algebra::{Expression, GraphPattern};
use spargebra::term::NamedNodePattern;

use super::pattern::{ExpressionExt, Node, PatternExt};

/// How often a statement mentions each variable, apart from the lists of its subqueries.
pub(super) struct Mentions {
    /// bounded: one entry for each variable in the text of a statement.
    whole: BTreeMap<Variable, usize>,
    /// The variables with a value from the caller, which reaches every part.
    given: BTreeSet<Variable>,
}

impl Mentions {
    pub(super) fn new(whole: &GraphPattern, given: Option<&GraphPattern>) -> Self {
        Self {
            whole: whole.mentions(),
            given: given.map(PatternExt::certain_variables).unwrap_or_default(),
        }
    }

    /// Whether another part of the statement, or the caller, can give a variable a value.
    fn elsewhere(&self, variable: &Variable, here: usize) -> bool {
        self.given.contains(variable) || self.whole.get(variable).is_some_and(|all| *all > here)
    }

    /// Whether a variable of a part that not every solution shows also occurs elsewhere.
    fn is_open(&self, part: &GraphPattern) -> bool {
        let shown = part.certain_variables();
        part.mentions()
            .iter()
            .any(|(variable, here)| !shown.contains(variable) && self.elsewhere(variable, *here))
    }

    /// Whether a part has the same solutions alone as it has between the others. A value from
    /// outside can also reach a part of it that does not give that value itself.
    fn is_closed(&self, part: &GraphPattern) -> bool {
        !part.any(false, &|node| match node {
            Node::Pattern(GraphPattern::Slice { .. }) => true,
            Node::Pattern(pattern) => self.is_open(pattern),
            _ => false,
        })
    }

    /// A pattern that has at least the solutions of a part, in every place. `None` if there
    /// is nothing to say about them.
    pub(super) fn envelope(&self, part: &GraphPattern) -> Option<GraphPattern> {
        if self.is_closed(part) {
            return Some(part.clone());
        }
        match part {
            GraphPattern::Join { left, right } => {
                match (self.envelope(left), self.envelope(right)) {
                    (Some(left), Some(right)) => Some(GraphPattern::Join {
                        left: Box::new(left),
                        right: Box::new(right),
                    }),
                    (left, right) => left.or(right),
                }
            }
            GraphPattern::Union { left, right } => Some(GraphPattern::Union {
                left: Box::new(self.envelope(left)?),
                right: Box::new(self.envelope(right)?),
            }),
            GraphPattern::Filter { expr, inner } => {
                let inner = self.envelope(inner)?;
                Some(if expr.is_settled_by(&inner) {
                    GraphPattern::Filter {
                        expr: expr.clone(),
                        inner: Box::new(inner),
                    }
                } else {
                    inner
                })
            }
            GraphPattern::Graph { name, inner } => Some(GraphPattern::Graph {
                name: name.clone(),
                inner: Box::new(self.envelope(inner)?),
            }),
            GraphPattern::LeftJoin { left: inner, .. }
            | GraphPattern::Minus { left: inner, .. }
            | GraphPattern::Extend { inner, .. }
            | GraphPattern::OrderBy { inner, .. }
            | GraphPattern::Distinct { inner }
            | GraphPattern::Reduced { inner }
            | GraphPattern::Slice { inner, .. } => self.envelope(inner),
            // Values from outside only choose among its solutions.
            GraphPattern::Values { .. } => Some(part.clone()),
            // Alone, a hidden variable would be compared with the one of the same name.
            _ => None,
        }
    }
}

pub(super) trait Settled {
    /// Whether an expression has one value on a solution, whatever surrounds the pattern.
    fn is_settled_by(&self, pattern: &GraphPattern) -> bool;
}

impl Settled for Expression {
    fn is_settled_by(&self, pattern: &GraphPattern) -> bool {
        self.variables()
            .is_some_and(|variables| variables.is_subset(&pattern.certain_variables()))
    }
}

trait Mentioned {
    fn mentions(&self) -> BTreeMap<Variable, usize>;
}

impl Mentioned for GraphPattern {
    fn mentions(&self) -> BTreeMap<Variable, usize> {
        let counts = std::cell::RefCell::new(BTreeMap::new());
        let count = |variable: &Variable| {
            *counts.borrow_mut().entry(variable.clone()).or_default() += 1;
        };
        self.any(true, &|node| {
            match node {
                Node::Pattern(
                    pattern @ (GraphPattern::Bgp { .. } | GraphPattern::Path { .. }),
                ) => pattern.certain_variables().iter().for_each(count),
                Node::Pattern(GraphPattern::Values { variables, .. }) => {
                    variables.iter().for_each(count);
                }
                Node::Pattern(
                    GraphPattern::Extend { variable, .. }
                    | GraphPattern::Graph {
                        name: NamedNodePattern::Variable(variable),
                        ..
                    },
                )
                | Node::Expression(Expression::Variable(variable) | Expression::Bound(variable)) => {
                    count(variable);
                }
                _ => {}
            }
            false
        });
        counts.into_inner()
    }
}
