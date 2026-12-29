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

/// The variables that a subquery calculates itself with `AS`, an aggregate or a last `BIND`.
pub fn calculated_variables(inner: &GraphPattern) -> Vec<&Variable> {
    match inner {
        GraphPattern::Extend {
            inner, variable, ..
        } => {
            let mut variables = calculated_variables(inner);
            variables.push(variable);
            variables
        }
        GraphPattern::Group {
            inner, aggregates, ..
        } => {
            let mut variables = calculated_variables(inner);
            variables.extend(aggregates.iter().map(|(variable, _)| variable));
            variables
        }
        GraphPattern::Filter { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner } => calculated_variables(inner),
        _ => Vec::new(),
    }
}

/// What a subquery knows of the row outside: the variables that it returns, except those that it
/// calculates. Their values are compared afterwards.
pub fn subquery_input(
    types: &VariableTypes,
    inner: &GraphPattern,
    variables: &[Variable],
) -> VariableTypes {
    let mut types = types.restricted_to(variables);
    for variable in calculated_variables(inner) {
        types.remove(variable);
    }
    types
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

/// Whether evaluating a pattern again can give other values, as with `RAND()`, `UUID()` or a
/// function that is not ours.
pub fn can_change(pattern: &GraphPattern) -> bool {
    changes(pattern, true)
}

/// Whether a pattern makes new values: `RAND()`, `UUID()`, `STRUUID()` or `BNODE()`. A group makes
/// them once for each of its own rows, however many rows of another group fit.
pub fn makes_new_values(pattern: &GraphPattern) -> bool {
    changes(pattern, false)
}

fn changes(pattern: &GraphPattern, with_unknown: bool) -> bool {
    let own = match pattern {
        GraphPattern::Filter { expression, .. }
        | GraphPattern::RdfLibFilter { expression, .. }
        | GraphPattern::Extend { expression, .. }
        | GraphPattern::LeftJoin { expression, .. } => expression_changes(expression, with_unknown),
        GraphPattern::Group { aggregates, .. } => {
            aggregates.iter().any(|(_, aggregate)| match aggregate {
                AggregateExpression::CountSolutions { .. } => false,
                AggregateExpression::FunctionCall { expr, .. } => {
                    expression_changes(expr, with_unknown)
                }
            })
        }
        GraphPattern::Service { .. } => with_unknown,
        _ => false,
    };
    own || children(pattern)
        .into_iter()
        .any(|child| changes(child, with_unknown))
}

fn expression_changes(expression: &Expression, with_unknown: bool) -> bool {
    let changes_too = |part: &Expression| expression_changes(part, with_unknown);
    match expression {
        Expression::NamedNode(_)
        | Expression::Literal(_)
        | Expression::Variable(_)
        | Expression::Bound(_) => false,
        Expression::FunctionCall(function, arguments) => {
            (match function {
                Function::Rand | Function::Uuid | Function::StrUuid | Function::BNode => true,
                // The casts. Any other function is not ours: we don't know what it does.
                Function::Custom(name) => with_unknown && !is_constant(name.as_str()),
                _ => false,
            }) || arguments.iter().any(changes_too)
        }
        Expression::Or(inner) | Expression::And(inner) | Expression::Coalesce(inner) => {
            inner.iter().any(changes_too)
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
        | Expression::Divide(a, b) => changes_too(a) || changes_too(b),
        Expression::UnaryPlus(inner) | Expression::UnaryMinus(inner) | Expression::Not(inner) => {
            changes_too(inner)
        }
        Expression::If(a, b, c) => changes_too(a) || changes_too(b) || changes_too(c),
        Expression::Exists(inner) => changes(inner, with_unknown),
    }
}

/// The casts of XSD, and `REGEX` and `REPLACE` as the SHACL engine names them.
fn is_constant(name: &str) -> bool {
    name.starts_with("urn:pyshacl-turbo:internal:")
        || xsd::STRING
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
