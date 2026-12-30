//! Which values from outside count as shared in `MINUS`.
//!
//! Inside `OPTIONAL`, RDFLib gives every pattern the values of the outer row. So both sides of
//! its `MINUS` share them, also a value that neither side uses, and `MINUS` removes every
//! compatible row. We do the same, except where the right side has more rows because a lazy join
//! inside its `MINUS`, `OPTIONAL` or `EXISTS` leaves out a row with another value. There such a
//! value would remove rows that nobody removes, so SPARQL 1.1 decides (section 18.5): a value
//! that not both sides use is not shared.
use crate::algebra::{
    AggregateExpression, Expression, GraphPattern, JoinAlgorithm, OrderExpression,
};
use oxrdf::Variable;
use std::collections::HashSet;

impl GraphPattern {
    /// The values from `outside` that do not count as shared in `left MINUS right`.
    pub fn unshared_outside_values<'a>(
        left: &Self,
        right: &Self,
        outside: impl Iterator<Item = &'a Variable>,
    ) -> Vec<Variable> {
        if !right.has_rows_by_comparison(false) {
            return Vec::new(); // bounded: empty.
        }
        let (left, right) = (left.used_variables(), right.used_variables());
        outside
            .filter(|name| !(left.contains(name) && right.contains(name)))
            .cloned()
            .collect() // bounded: the variables of one query.
    }

    // bounded: the variables of one query.
    fn used_variables(&self) -> HashSet<&Variable> {
        let mut variables = HashSet::new();
        self.lookup_used_variables(&mut |variable| {
            variables.insert(variable);
        });
        variables
    }

    /// Whether this pattern can have more rows because a lazy join leaves some out. `negated` is
    /// whether it stands where fewer rows can mean more rows outside.
    fn has_rows_by_comparison(&self, negated: bool) -> bool {
        match self {
            Self::Values { .. }
            | Self::QuadPattern { .. }
            | Self::Path { .. }
            | Self::Graph { .. }
            | Self::Service { .. } => false,
            Self::Join {
                left,
                right,
                algorithm,
            } => {
                negated && algorithm.can_leave_out_rows(right)
                    || left.has_rows_by_comparison(negated)
                    || right.has_rows_by_comparison(negated)
            }
            #[cfg(feature = "sep-0006")]
            Self::Lateral { left, right } => {
                left.has_rows_by_comparison(negated) || right.has_rows_by_comparison(negated)
            }
            Self::Minus { left, right, .. } => {
                left.has_rows_by_comparison(negated) || right.has_rows_by_comparison(true)
            }
            Self::LeftJoin {
                left,
                right,
                expression,
                ..
            } => {
                left.has_rows_by_comparison(negated)
                    || right.has_rows_by_comparison(true)
                    || expression.has_rows_by_comparison()
            }
            Self::Filter { inner, expression }
            | Self::RdfLibFilter {
                inner, expression, ..
            }
            | Self::Extend {
                inner, expression, ..
            } => inner.has_rows_by_comparison(negated) || expression.has_rows_by_comparison(),
            Self::Union { inner } => inner
                .iter()
                .any(|branch| branch.has_rows_by_comparison(negated)),
            Self::OrderBy { inner, expression } => {
                inner.has_rows_by_comparison(negated)
                    || expression.iter().any(|order| match order {
                        OrderExpression::Asc(value) | OrderExpression::Desc(value) => {
                            value.has_rows_by_comparison()
                        }
                    })
            }
            // The number of rows is a value there, and a filter can ask for 0.
            Self::Group {
                inner, aggregates, ..
            } => {
                inner.has_rows_by_comparison(true)
                    || aggregates.iter().any(|(_, aggregate)| match aggregate {
                        AggregateExpression::FunctionCall { expr, .. } => {
                            expr.has_rows_by_comparison()
                        }
                        AggregateExpression::CountSolutions { .. } => false,
                    })
            }
            Self::Project { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. } => inner.has_rows_by_comparison(negated),
        }
    }
}

impl JoinAlgorithm {
    /// Without initial values a join compares only if it has no unsafe variable.
    fn can_leave_out_rows(&self, right: &GraphPattern) -> bool {
        let Self::RdfLibLazy {
            compared_variables,
            unsafe_variables: Some(unsafe_variables),
            ..
        } = self
        else {
            return false;
        };
        if !unsafe_variables.is_empty() {
            return false;
        }
        let right = right.used_variables();
        compared_variables
            .iter()
            .any(|variable| right.contains(variable))
    }
}

impl Expression {
    fn has_rows_by_comparison(&self) -> bool {
        match self {
            Self::NamedNode(_) | Self::Literal(_) | Self::Variable(_) | Self::Bound(_) => false,
            Self::Exists(pattern) => pattern.has_rows_by_comparison(true),
            Self::Or(inner)
            | Self::And(inner)
            | Self::Coalesce(inner)
            | Self::FunctionCall(_, inner) => inner.iter().any(Self::has_rows_by_comparison),
            Self::Equal(a, b)
            | Self::SameTerm(a, b)
            | Self::Greater(a, b)
            | Self::GreaterOrEqual(a, b)
            | Self::Less(a, b)
            | Self::LessOrEqual(a, b)
            | Self::Add(a, b)
            | Self::Subtract(a, b)
            | Self::Multiply(a, b)
            | Self::Divide(a, b) => a.has_rows_by_comparison() || b.has_rows_by_comparison(),
            Self::UnaryPlus(inner) | Self::UnaryMinus(inner) | Self::Not(inner) => {
                inner.has_rows_by_comparison()
            }
            Self::If(a, b, c) => [a, b, c]
                .into_iter()
                .any(|part| part.has_rows_by_comparison()),
        }
    }
}
