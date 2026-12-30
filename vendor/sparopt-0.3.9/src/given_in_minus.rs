//! Which values from outside count as shared in `MINUS`.
//!
//! Inside `OPTIONAL`, RDFLib gives every pattern the values of the outer row. So both sides of
//! its `MINUS` share them, also a value that neither side uses, and `MINUS` removes every
//! compatible row. We do the same, except where a lazy join on the right side leaves out rows
//! with another value. If it left them out because of the outer row, `MINUS` would remove too
//! little, or too much. So there SPARQL 1.1 decides (section 18.5): the right side does not see
//! the outer row, and `MINUS` only looks at variables that both sides use.
use crate::algebra::{
    AggregateExpression, Expression, GraphPattern, JoinAlgorithm, OrderExpression,
};
use oxrdf::Variable;
use std::collections::HashSet;

impl GraphPattern {
    /// The variables from `outside` that `left MINUS right` does not look at, or `None` if the
    /// outer row counts as in RDFLib.
    pub fn ignored_in_minus<'a>(
        left: &Self,
        right: &Self,
        outside: impl Iterator<Item = &'a Variable>,
    ) -> Option<Vec<Variable>> {
        if !right.compares() {
            return None;
        }
        let (left, right) = (left.used_variables(), right.used_variables());
        Some(
            outside
                .filter(|name| !(left.contains(name) && right.contains(name)))
                .cloned()
                .collect(), // bounded: the variables of one query.
        )
    }

    /// Whether this pattern of a subquery that returns `variables` uses one of `outside` that it
    /// does not return.
    pub fn hides_one_of(&self, variables: &[Variable], outside: &[Variable]) -> bool {
        // This runs whenever a query starts, so first what costs no memory.
        let mut hidden = outside
            .iter()
            .filter(|name| !variables.contains(name))
            .peekable();
        if hidden.peek().is_none() {
            return false;
        }
        let mut names = self.used_variables();
        let mut pattern = self;
        while let Self::Extend { inner, .. }
        | Self::Filter { inner, .. }
        | Self::RdfLibFilter { inner, .. }
        | Self::OrderBy { inner, .. }
        | Self::Distinct { inner }
        | Self::Reduced { inner }
        | Self::Slice { inner, .. }
        | Self::Group { inner, .. } = pattern
        {
            pattern = inner;
            names.extend(pattern.used_variables());
        }
        hidden.any(|name| names.contains(name))
    }

    /// Whether a row of this pattern can have another value than the row that it starts with. A
    /// plain pattern only finds what fits that row, also in a subquery.
    fn can_give_another_value(&self) -> bool {
        match self {
            Self::Values { .. }
            | Self::QuadPattern { .. }
            | Self::Path { .. }
            | Self::Graph { .. } => false,
            Self::Extend { .. } | Self::Group { .. } | Self::Service { .. } => true,
            Self::Join { left, right, .. } | Self::LeftJoin { left, right, .. } => {
                left.can_give_another_value() || right.can_give_another_value()
            }
            #[cfg(feature = "sep-0006")]
            Self::Lateral { left, right } => {
                left.can_give_another_value() || right.can_give_another_value()
            }
            Self::Union { inner } => inner.iter().any(Self::can_give_another_value),
            Self::Minus { left: inner, .. }
            | Self::Project { inner, .. }
            | Self::Filter { inner, .. }
            | Self::RdfLibFilter { inner, .. }
            | Self::OrderBy { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. } => inner.can_give_another_value(),
        }
    }

    // bounded: the variables of one query.
    fn used_variables(&self) -> HashSet<&Variable> {
        let mut variables = HashSet::new();
        self.lookup_used_variables(&mut |variable| {
            variables.insert(variable);
        });
        variables
    }

    /// Whether a lazy join in this pattern can leave out a row.
    fn compares(&self) -> bool {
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
            } => algorithm.can_leave_out_rows(right) || left.compares() || right.compares(),
            #[cfg(feature = "sep-0006")]
            Self::Lateral { left, right } => left.compares() || right.compares(),
            Self::Minus { left, right, .. } => left.compares() || right.compares(),
            Self::LeftJoin {
                left,
                right,
                expression,
                ..
            } => left.compares() || right.compares() || expression.compares(),
            Self::Filter { inner, expression }
            | Self::RdfLibFilter {
                inner, expression, ..
            }
            | Self::Extend {
                inner, expression, ..
            } => inner.compares() || expression.compares(),
            Self::Union { inner } => inner.iter().any(|branch| branch.compares()),
            Self::OrderBy { inner, expression } => {
                inner.compares()
                    || expression.iter().any(|order| match order {
                        OrderExpression::Asc(value) | OrderExpression::Desc(value) => {
                            value.compares()
                        }
                    })
            }
            Self::Group {
                inner, aggregates, ..
            } => {
                inner.compares()
                    || aggregates.iter().any(|(_, aggregate)| match aggregate {
                        AggregateExpression::FunctionCall { expr, .. } => expr.compares(),
                        AggregateExpression::CountSolutions { .. } => false,
                    })
            }
            Self::Project { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. } => inner.compares(),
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
        if !unsafe_variables.is_empty() || !right.can_give_another_value() {
            return false;
        }
        let right = right.used_variables();
        compared_variables
            .iter()
            .any(|variable| right.contains(variable))
    }
}

impl Expression {
    fn compares(&self) -> bool {
        match self {
            Self::NamedNode(_) | Self::Literal(_) | Self::Variable(_) | Self::Bound(_) => false,
            Self::Exists(pattern) => pattern.compares(),
            Self::Or(inner)
            | Self::And(inner)
            | Self::Coalesce(inner)
            | Self::FunctionCall(_, inner) => inner.iter().any(Self::compares),
            Self::Equal(a, b)
            | Self::SameTerm(a, b)
            | Self::Greater(a, b)
            | Self::GreaterOrEqual(a, b)
            | Self::Less(a, b)
            | Self::LessOrEqual(a, b)
            | Self::Add(a, b)
            | Self::Subtract(a, b)
            | Self::Multiply(a, b)
            | Self::Divide(a, b) => a.compares() || b.compares(),
            Self::UnaryPlus(inner) | Self::UnaryMinus(inner) | Self::Not(inner) => inner.compares(),
            Self::If(a, b, c) => [a, b, c].into_iter().any(|part| part.compares()),
        }
    }
}
