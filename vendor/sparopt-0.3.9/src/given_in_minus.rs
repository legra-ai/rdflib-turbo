//! Which values from outside count as shared in `MINUS`.
//!
//! Inside `OPTIONAL`, RDFLib gives every pattern the values of the outer row. So both sides of
//! its `MINUS` share them, also a value that neither side uses, and `MINUS` removes every
//! compatible row. We do the same, except where a lazy join on the right side leaves out rows
//! with another value. If it left them out because of the outer row, `MINUS` would remove too
//! little, or too much. So there SPARQL 1.1 decides (section 18.5): the right side does not see
//! the outer values that such a join compares, and MINUS only looks at variables that both sides
//! use.
use crate::algebra::{
    AggregateExpression, Expression, GraphPattern, JoinAlgorithm, OrderExpression,
};
use oxrdf::Variable;
use std::collections::HashSet;

/// What the values from outside do in one `MINUS`.
#[derive(Default)]
pub struct OutsideInMinus {
    /// MINUS does not look at them, because not both sides use them.
    pub ignored: Vec<Variable>,
    /// The right side does not see their values.
    pub hidden: Vec<Variable>,
}

impl OutsideInMinus {
    pub fn new<'a>(
        left: &GraphPattern,
        right: &GraphPattern,
        outside: impl Iterator<Item = &'a Variable>,
    ) -> Self {
        let mut compared = HashSet::new(); // bounded: the variables of one query.
        right.add_compared_variables(&mut compared);
        if compared.is_empty() {
            return Self::default();
        }
        let (left, right) = (left.used_variables(), right.used_variables());
        let mut found = Self::default();
        for name in outside {
            if !(left.contains(name) && right.contains(name)) {
                found.ignored.push(name.clone());
            }
            if compared.contains(name) {
                found.hidden.push(name.clone());
            }
        }
        found
    }
}

impl GraphPattern {
    // bounded: the variables of one query.
    fn used_variables(&self) -> HashSet<&Variable> {
        let mut variables = HashSet::new();
        self.lookup_used_variables(&mut |variable| {
            variables.insert(variable);
        });
        variables
    }

    /// Adds the variables for which a lazy join in this pattern can leave out a row.
    fn add_compared_variables<'a>(&'a self, found: &mut HashSet<&'a Variable>) {
        match self {
            Self::Values { .. }
            | Self::QuadPattern { .. }
            | Self::Path { .. }
            | Self::Graph { .. }
            | Self::Service { .. } => {}
            Self::Join {
                left,
                right,
                algorithm,
            } => {
                found.extend(algorithm.variables_that_leave_out_rows(right));
                left.add_compared_variables(found);
                right.add_compared_variables(found);
            }
            #[cfg(feature = "sep-0006")]
            Self::Lateral { left, right } => {
                left.add_compared_variables(found);
                right.add_compared_variables(found);
            }
            Self::Minus { left, right, .. } => {
                left.add_compared_variables(found);
                right.add_compared_variables(found);
            }
            Self::LeftJoin {
                left,
                right,
                expression,
                ..
            } => {
                left.add_compared_variables(found);
                right.add_compared_variables(found);
                expression.add_compared_variables(found);
            }
            Self::Filter { inner, expression }
            | Self::RdfLibFilter {
                inner, expression, ..
            }
            | Self::Extend {
                inner, expression, ..
            } => {
                inner.add_compared_variables(found);
                expression.add_compared_variables(found);
            }
            Self::Union { inner } => {
                for branch in inner {
                    branch.add_compared_variables(found);
                }
            }
            Self::OrderBy { inner, expression } => {
                inner.add_compared_variables(found);
                for order in expression {
                    let (OrderExpression::Asc(value) | OrderExpression::Desc(value)) = order;
                    value.add_compared_variables(found);
                }
            }
            Self::Group {
                inner, aggregates, ..
            } => {
                inner.add_compared_variables(found);
                for (_, aggregate) in aggregates {
                    if let AggregateExpression::FunctionCall { expr, .. } = aggregate {
                        expr.add_compared_variables(found);
                    }
                }
            }
            Self::Project { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. } => inner.add_compared_variables(found),
        }
    }
}

impl JoinAlgorithm {
    /// Without initial values a join compares only if it has no unsafe variable.
    fn variables_that_leave_out_rows<'a>(&'a self, right: &GraphPattern) -> Vec<&'a Variable> {
        let Self::RdfLibLazy {
            compared_variables,
            unsafe_variables: Some(unsafe_variables),
            ..
        } = self
        else {
            return Vec::new(); // bounded: empty.
        };
        if !unsafe_variables.is_empty() {
            return Vec::new(); // bounded: empty.
        }
        let right = right.used_variables();
        compared_variables
            .iter()
            .filter(|variable| right.contains(variable))
            .collect() // bounded: the variables of one query.
    }
}

impl Expression {
    fn add_compared_variables<'a>(&'a self, found: &mut HashSet<&'a Variable>) {
        match self {
            Self::NamedNode(_) | Self::Literal(_) | Self::Variable(_) | Self::Bound(_) => {}
            Self::Exists(pattern) => pattern.add_compared_variables(found),
            Self::Or(inner)
            | Self::And(inner)
            | Self::Coalesce(inner)
            | Self::FunctionCall(_, inner) => {
                for part in inner {
                    part.add_compared_variables(found);
                }
            }
            Self::Equal(a, b)
            | Self::SameTerm(a, b)
            | Self::Greater(a, b)
            | Self::GreaterOrEqual(a, b)
            | Self::Less(a, b)
            | Self::LessOrEqual(a, b)
            | Self::Add(a, b)
            | Self::Subtract(a, b)
            | Self::Multiply(a, b)
            | Self::Divide(a, b) => {
                a.add_compared_variables(found);
                b.add_compared_variables(found);
            }
            Self::UnaryPlus(inner) | Self::UnaryMinus(inner) | Self::Not(inner) => {
                inner.add_compared_variables(found);
            }
            Self::If(a, b, c) => {
                for part in [a, b, c] {
                    part.add_compared_variables(found);
                }
            }
        }
    }
}
