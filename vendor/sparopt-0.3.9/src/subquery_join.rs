//! When a subquery can be evaluated once for each row that it is joined with.

use crate::algebra::{AggregateExpression, Expression, GraphPattern};
use crate::type_inference::{VariableType, VariableTypes, infer_graph_pattern_types};
use oxrdf::Variable;
use oxrdf::vocab::xsd;
use spargebra::algebra::Function;

/// How a pattern uses the variables that have a value in the row outside.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Never,
    Always,
    /// Some rows have no value. They would take the value of the row outside, and then
    /// `DISTINCT` or `GROUP BY` puts them together with rows that have it.
    Sometimes,
}

impl Use {
    fn of(variable: &Variable, inner_types: &VariableTypes) -> Self {
        let inner_type = inner_types.get(variable);
        if inner_type == VariableType::UNDEF {
            Self::Never
        } else if inner_type.undef {
            Self::Sometimes
        } else {
            Self::Always
        }
    }
}

fn given(entry_types: &VariableTypes) -> impl Iterator<Item = &Variable> {
    entry_types
        .iter()
        .filter(|(_, entry_type)| **entry_type != VariableType::UNDEF)
        .map(|(variable, _)| variable)
}

/// `DISTINCT` of the rows that fit one outer row: the same as those of all distinct rows.
pub fn is_distinct_fit(inner_types: &VariableTypes, entry_types: &VariableTypes) -> bool {
    given(entry_types).all(|variable| Use::of(variable, inner_types) != Use::Sometimes)
}

/// The groups that fit one outer row need all their rows, so it may only choose whole groups.
/// Without a key there is a group for no rows too.
pub fn is_group_fit(
    keys: &[Variable],
    aggregates: &[(Variable, AggregateExpression)],
    inner_types: &VariableTypes,
    entry_types: &VariableTypes,
) -> bool {
    !keys.is_empty()
        && given(entry_types).all(|variable| {
            let is_result = aggregates.iter().any(|(result, _)| result == variable);
            !is_result
                && match Use::of(variable, inner_types) {
                    Use::Never => !keys.contains(variable),
                    Use::Always => keys.contains(variable),
                    Use::Sometimes => false,
                }
        })
}

/// A row of the right side removes the rows of the left side that it shares a variable with, if
/// all shared variables are equal. Given a value, both sides have it: the left side has to
/// have it already, and the two have to share a variable anyway.
pub fn is_minus_fit(
    left: &GraphPattern,
    right: &GraphPattern,
    unshared: &[Variable],
    global_input_types: &VariableTypes,
    entry_types: &VariableTypes,
) -> bool {
    let left_types = infer_graph_pattern_types(left, global_input_types.clone());
    let right_types = infer_graph_pattern_types(right, global_input_types.clone());
    // What the two sides bind themselves, whatever they are given.
    let own_left_types = infer_graph_pattern_types(left, VariableTypes::default());
    let own_right_types = infer_graph_pattern_types(right, VariableTypes::default());
    given(entry_types).all(|variable| {
        Use::of(variable, &right_types) == Use::Never
            || Use::of(variable, &left_types) == Use::Always
    }) && given(entry_types).any(|variable| {
        !unshared.contains(variable)
            && Use::of(variable, &own_left_types) == Use::Always
            && Use::of(variable, &own_right_types) == Use::Always
    })
}

/// A subquery and `MINUS` read all their rows, whatever the next pattern needs. So a loop has to
/// read less for the rows outside than one evaluation on its own.
pub fn reads_all_rows(pattern: &GraphPattern) -> bool {
    matches!(
        pattern,
        GraphPattern::Project { .. }
            | GraphPattern::Group { .. }
            | GraphPattern::Distinct { .. }
            | GraphPattern::Minus { .. }
    ) || children(pattern).into_iter().any(reads_all_rows)
}

/// Whether evaluating a pattern again can give other values, as with `RAND()` and `UUID()`.
pub fn can_change(pattern: &GraphPattern) -> bool {
    let own = match pattern {
        GraphPattern::Filter { expression, .. }
        | GraphPattern::RdfLibFilter { expression, .. }
        | GraphPattern::Extend { expression, .. }
        | GraphPattern::LeftJoin { expression, .. } => can_expression_change(expression),
        GraphPattern::Group { aggregates, .. } => {
            aggregates.iter().any(|(_, aggregate)| match aggregate {
                AggregateExpression::CountSolutions { .. } => false,
                AggregateExpression::FunctionCall { expr, .. } => can_expression_change(expr),
            })
        }
        GraphPattern::Service { .. } => true,
        _ => false,
    };
    own || children(pattern).into_iter().any(can_change)
}

fn can_expression_change(expression: &Expression) -> bool {
    match expression {
        Expression::NamedNode(_)
        | Expression::Literal(_)
        | Expression::Variable(_)
        | Expression::Bound(_) => false,
        Expression::FunctionCall(function, arguments) => {
            (match function {
                Function::Rand | Function::Uuid | Function::StrUuid | Function::BNode => true,
                // The casts. Any other function is not ours: we don't know what it does.
                Function::Custom(name) => !is_cast(name.as_str()),
                _ => false,
            }) || arguments.iter().any(can_expression_change)
        }
        Expression::Or(inner) | Expression::And(inner) | Expression::Coalesce(inner) => {
            inner.iter().any(can_expression_change)
        }
        Expression::Equal(a, b)
        | Expression::SameTerm(a, b)
        | Expression::Greater(a, b)
        | Expression::GreaterOrEqual(a, b)
        | Expression::Less(a, b)
        | Expression::LessOrEqual(a, b)
        | Expression::Add(a, b)
        | Expression::Subtract(a, b)
        | Expression::Multiply(a, b)
        | Expression::Divide(a, b) => can_expression_change(a) || can_expression_change(b),
        Expression::UnaryPlus(inner) | Expression::UnaryMinus(inner) | Expression::Not(inner) => {
            can_expression_change(inner)
        }
        Expression::If(a, b, c) => [a, b, c]
            .into_iter()
            .any(|part| can_expression_change(part)),
        Expression::Exists(inner) => can_change(inner),
    }
}

fn is_cast(name: &str) -> bool {
    xsd::STRING
        .as_str()
        .strip_suffix("string")
        .is_some_and(|namespace| name.starts_with(namespace))
}

fn children(pattern: &GraphPattern) -> Vec<&GraphPattern> {
    match pattern {
        GraphPattern::Values { .. }
        | GraphPattern::QuadPattern { .. }
        | GraphPattern::Path { .. }
        | GraphPattern::Graph { .. } => Vec::new(),
        GraphPattern::Join { left, right, .. }
        | GraphPattern::LeftJoin { left, right, .. }
        | GraphPattern::Minus { left, right, .. } => vec![left, right],
        #[cfg(feature = "sep-0006")]
        GraphPattern::Lateral { left, right } => vec![left, right],
        GraphPattern::Union { inner } => inner.iter().collect(),
        GraphPattern::Filter { inner, .. }
        | GraphPattern::RdfLibFilter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::Group { inner, .. }
        | GraphPattern::Service { inner, .. } => vec![inner],
    }
}
