//! Questions about the parts of a graph pattern.

use std::collections::BTreeSet;

use oxigraph::model::Variable;
use spargebra::algebra::{
    AggregateExpression, AggregateFunction, Expression, Function, GraphPattern, OrderExpression,
};
use spargebra::term::{NamedNodePattern, TermPattern, TriplePattern};

/// A node of a statement's algebra.
#[derive(Clone, Copy)]
pub(super) enum Node<'a> {
    Pattern(&'a GraphPattern),
    Expression(&'a Expression),
    Aggregate(&'a AggregateExpression),
}

pub(super) trait PatternExt {
    /// The patterns directly inside this one, and its expressions.
    fn parts(&self) -> Vec<Node<'_>>;

    /// Whether a node of this pattern has a property. A `SERVICE` counts as one node,
    /// unless `services` asks for what is inside it.
    fn any(&self, services: bool, found: &dyn Fn(Node<'_>) -> bool) -> bool;

    /// The variables that every solution binds.
    fn certain_variables(&self) -> BTreeSet<Variable>;

    /// Whether two evaluations of the pattern may differ on the same data.
    fn varies(&self) -> bool;
}

pub(super) trait ExpressionExt {
    /// Whether an expression has a node with a property, also inside an `EXISTS`.
    fn any(&self, services: bool, found: &dyn Fn(Node<'_>) -> bool) -> bool;

    /// The variables of an expression, or `None` if its value depends on more than these.
    fn variables(&self) -> Option<BTreeSet<Variable>>;
}

impl ExpressionExt for Expression {
    fn any(&self, services: bool, found: &dyn Fn(Node<'_>) -> bool) -> bool {
        let mut result = false;
        self.walk(&mut |expression| {
            result = result
                || found(Node::Expression(expression))
                || matches!(expression, Self::Exists(pattern) if pattern.any(services, found));
        });
        result
    }

    fn variables(&self) -> Option<BTreeSet<Variable>> {
        let mut variables = BTreeSet::new();
        let mut closed = true;
        self.walk(&mut |expression| match expression {
            Self::Variable(variable) | Self::Bound(variable) => {
                variables.insert(variable.clone());
            }
            Self::Exists(_) => closed = false,
            expression if expression_varies(expression) => closed = false,
            _ => {}
        });
        closed.then_some(variables)
    }
}

fn expression_varies(expression: &Expression) -> bool {
    matches!(
        expression,
        Expression::FunctionCall(
            Function::Rand | Function::Uuid | Function::StrUuid | Function::BNode | Function::Now,
            _
        )
    )
}

impl PatternExt for GraphPattern {
    fn parts(&self) -> Vec<Node<'_>> {
        match self {
            Self::Join { left, right }
            | Self::Union { left, right }
            | Self::Minus { left, right, .. } => vec![Node::Pattern(left), Node::Pattern(right)],
            Self::LeftJoin {
                left,
                right,
                expression,
            } => [Node::Pattern(left), Node::Pattern(right)]
                .into_iter()
                .chain(expression.as_ref().map(Node::Expression))
                .collect(),
            Self::Filter { expr, inner } => vec![Node::Pattern(inner), Node::Expression(expr)],
            Self::Extend {
                inner, expression, ..
            } => vec![Node::Pattern(inner), Node::Expression(expression)],
            Self::OrderBy { inner, expression } => [Node::Pattern(inner)]
                .into_iter()
                .chain(expression.iter().map(|order| match order {
                    OrderExpression::Asc(value) | OrderExpression::Desc(value) => {
                        Node::Expression(value)
                    }
                }))
                .collect(),
            Self::Group {
                inner, aggregates, ..
            } => [Node::Pattern(inner)]
                .into_iter()
                .chain(aggregates.iter().map(|(_, value)| Node::Aggregate(value)))
                .collect(),
            Self::Graph { inner, .. }
            | Self::Project { inner, .. }
            | Self::ProjectWithSourceScope { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. }
            | Self::Service { inner, .. } => vec![Node::Pattern(inner)],
            _ => Vec::new(),
        }
    }

    fn any(&self, services: bool, found: &dyn Fn(Node<'_>) -> bool) -> bool {
        if found(Node::Pattern(self)) {
            return true;
        }
        if !services && matches!(self, Self::Service { .. }) {
            return false;
        }
        self.parts().into_iter().any(|part| match part {
            Node::Pattern(pattern) => pattern.any(services, found),
            Node::Expression(expression) => expression.any(services, found),
            Node::Aggregate(aggregate) => {
                found(part)
                    || matches!(aggregate, AggregateExpression::FunctionCall { expr, .. }
                        if expr.any(services, found))
            }
        })
    }

    fn certain_variables(&self) -> BTreeSet<Variable> {
        match self {
            Self::Bgp { patterns } => {
                let mut result = BTreeSet::new();
                for pattern in patterns {
                    triple_variables(pattern, &mut result);
                }
                result
            }
            Self::Path {
                subject, object, ..
            } => {
                let mut result = BTreeSet::new();
                term_variables(subject, &mut result);
                term_variables(object, &mut result);
                result
            }
            Self::Join { left, right } => &left.certain_variables() | &right.certain_variables(),
            Self::Union { left, right } => &left.certain_variables() & &right.certain_variables(),
            Self::LeftJoin { left, .. } | Self::Minus { left, .. } => left.certain_variables(),
            Self::Graph { name, inner } => {
                let mut result = inner.certain_variables();
                if let NamedNodePattern::Variable(variable) = name {
                    result.insert(variable.clone());
                }
                result
            }
            Self::Values {
                variables,
                bindings,
            } => variables
                .iter()
                .enumerate()
                .filter(|(column, _)| bindings.iter().all(|row| row[*column].is_some()))
                .map(|(_, variable)| variable.clone())
                .collect(),
            Self::Filter { inner, .. }
            | Self::Extend { inner, .. }
            | Self::OrderBy { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. } => inner.certain_variables(),
            Self::Project { inner, variables }
            | Self::ProjectWithSourceScope {
                inner, variables, ..
            }
            | Self::Group {
                inner, variables, ..
            } => {
                let certain = inner.certain_variables();
                variables
                    .iter()
                    .filter(|variable| certain.contains(variable))
                    .cloned()
                    .collect()
            }
            Self::Service { inner, silent, .. } if !silent => inner.certain_variables(),
            _ => BTreeSet::new(),
        }
    }

    fn varies(&self) -> bool {
        self.any(true, &|node| match node {
            // Without a total order, a limit may choose other rows each time.
            Node::Pattern(pattern) => matches!(pattern, Self::Slice { .. }),
            Node::Expression(expression) => expression_varies(expression),
            Node::Aggregate(aggregate) => matches!(
                aggregate,
                AggregateExpression::FunctionCall {
                    name: AggregateFunction::Sample | AggregateFunction::GroupConcat { .. },
                    ..
                }
            ),
        })
    }
}

fn triple_variables(triple: &TriplePattern, result: &mut BTreeSet<Variable>) {
    term_variables(&triple.subject, result);
    if let NamedNodePattern::Variable(variable) = &triple.predicate {
        result.insert(variable.clone());
    }
    term_variables(&triple.object, result);
}

fn term_variables(term: &TermPattern, result: &mut BTreeSet<Variable>) {
    match term {
        TermPattern::Variable(variable) => {
            result.insert(variable.clone());
        }
        TermPattern::Triple(triple) => triple_variables(triple, result),
        _ => {}
    }
}

/// What a visitor of a `SERVICE` may change: its pattern and its `SILENT`.
pub(super) type ServiceVisitor<'a> =
    dyn FnMut(&NamedNodePattern, &mut GraphPattern, &mut bool) + 'a;

pub(super) trait ServicesMut {
    /// Visit each `SERVICE`, but not those inside another one.
    fn for_each_service(&mut self, visit: &mut ServiceVisitor<'_>);
}

impl ServicesMut for GraphPattern {
    fn for_each_service(&mut self, visit: &mut ServiceVisitor<'_>) {
        match self {
            Self::Service {
                name,
                inner,
                silent,
            } => visit(name, inner, silent),
            Self::Join { left, right }
            | Self::Union { left, right }
            | Self::Minus { left, right, .. } => {
                left.for_each_service(visit);
                right.for_each_service(visit);
            }
            Self::LeftJoin {
                left,
                right,
                expression,
            } => {
                left.for_each_service(visit);
                right.for_each_service(visit);
                if let Some(expression) = expression {
                    expression.for_each_service(visit);
                }
            }
            Self::Filter {
                expr: expression,
                inner,
            }
            | Self::Extend {
                inner, expression, ..
            } => {
                inner.for_each_service(visit);
                expression.for_each_service(visit);
            }
            Self::OrderBy { inner, expression } => {
                inner.for_each_service(visit);
                for order in expression {
                    match order {
                        OrderExpression::Asc(value) | OrderExpression::Desc(value) => {
                            value.for_each_service(visit);
                        }
                    }
                }
            }
            Self::Group {
                inner, aggregates, ..
            } => {
                inner.for_each_service(visit);
                for (_, aggregate) in aggregates {
                    if let AggregateExpression::FunctionCall { expr, .. } = aggregate {
                        expr.for_each_service(visit);
                    }
                }
            }
            Self::Graph { inner, .. }
            | Self::Project { inner, .. }
            | Self::ProjectWithSourceScope { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. } => inner.for_each_service(visit),
            _ => {}
        }
    }
}

impl ServicesMut for Expression {
    fn for_each_service(&mut self, visit: &mut ServiceVisitor<'_>) {
        match self {
            Self::Exists(pattern) => pattern.for_each_service(visit),
            Self::UnaryPlus(inner) | Self::UnaryMinus(inner) | Self::Not(inner) => {
                inner.for_each_service(visit);
            }
            Self::Or(left, right)
            | Self::And(left, right)
            | Self::Equal(left, right)
            | Self::SameTerm(left, right)
            | Self::Greater(left, right)
            | Self::GreaterOrEqual(left, right)
            | Self::Less(left, right)
            | Self::LessOrEqual(left, right)
            | Self::Add(left, right)
            | Self::Subtract(left, right)
            | Self::Multiply(left, right)
            | Self::Divide(left, right) => {
                left.for_each_service(visit);
                right.for_each_service(visit);
            }
            Self::If(condition, left, right) => {
                condition.for_each_service(visit);
                left.for_each_service(visit);
                right.for_each_service(visit);
            }
            Self::Coalesce(values) | Self::FunctionCall(_, values) => {
                for value in values {
                    value.for_each_service(visit);
                }
            }
            Self::In(value, values) => {
                value.for_each_service(visit);
                for value in values {
                    value.for_each_service(visit);
                }
            }
            Self::Variable(_) | Self::Bound(_) | Self::NamedNode(_) | Self::Literal(_) => {}
        }
    }
}
