//! How a `GRAPH` group meets its graph name.
//!
//! SPARQL 1.1 evaluates the group once for each named graph, and joins the rows
//! with the graph name afterwards (section 18.6). The usual plan writes the graph
//! name into the patterns of the group instead, so that one index scan answers all
//! graphs. That is the same only for some groups. This module knows these groups;
//! any other group is evaluated for one graph at a time.
use crate::rdflib::Lowering;
use oxrdf::{NamedNode, Variable};
use spargebra::algebra::{AggregateExpression, Expression, GraphPattern, OrderExpression};
use spargebra::term::{NamedNodePattern, TermPattern, TriplePattern};
use std::cell::Cell;

/// The plan of one `GRAPH` group.
pub(crate) enum GraphPlan {
    /// The graph name goes into the patterns of this rewritten group.
    InPatterns(GraphPattern),
    /// The group is evaluated for one named graph at a time.
    PerGraph(Variable),
}

impl GraphPlan {
    pub(crate) fn new(name: &NamedNodePattern, group: &GraphPattern, mode: Lowering<'_>) -> Self {
        match name {
            // One graph: only its existence can be left unchecked.
            NamedNodePattern::NamedNode(_) => Self::InPatterns(if meets_graph(group) {
                group.clone()
            } else if mode.rdflib {
                exists_beside(group.clone())
            } else {
                checked(group.clone())
            }),
            NamedNodePattern::Variable(name) => {
                let patterns = InPatterns {
                    name,
                    rdflib: mode.rdflib,
                };
                if !per_graph_only() && !mode.remote && patterns.fits(group, false) {
                    let rewrite = Rewrite {
                        name,
                        checks: Cell::new(false),
                    };
                    let group = rewrite.group(group, true);
                    // RDFLib's evaluation order gives the right side of a join only the
                    // values of its left side. A check there can miss the graph name.
                    if !(mode.rdflib && rewrite.checks.get()) {
                        return Self::InPatterns(group);
                    }
                }
                Self::PerGraph(name.clone())
            }
        }
    }
}

#[cfg(feature = "per-graph-only")]
fn per_graph_only() -> bool {
    true
}

#[cfg(not(feature = "per-graph-only"))]
fn per_graph_only() -> bool {
    false
}

/// `GRAPH ?g { P } FILTER(?g = <x>)` reads only one graph: it has the rows of
/// `GRAPH <x> { P }`, joined with `<x>` as the value of `?g`.
pub(crate) fn select_graph(pattern: &GraphPattern, filter: &Expression) -> Option<GraphPattern> {
    match filter {
        Expression::And(a, b) => match select_graph(pattern, a) {
            Some(pattern) => select_graph(&pattern, b).or(Some(pattern)),
            None => select_graph(pattern, b),
        },
        Expression::Equal(a, b) | Expression::SameTerm(a, b) => match (a.as_ref(), b.as_ref()) {
            (Expression::Variable(name), Expression::NamedNode(graph))
            | (Expression::NamedNode(graph), Expression::Variable(name)) => {
                with_graph(pattern, name, graph)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Follow only the parts whose rows are all rows of the result, so that the filter
/// holds for each of them.
fn with_graph(pattern: &GraphPattern, name: &Variable, graph: &NamedNode) -> Option<GraphPattern> {
    let inside = |pattern: &GraphPattern| with_graph(pattern, name, graph).map(Box::new);
    Some(match pattern {
        GraphPattern::Graph {
            inner,
            name: NamedNodePattern::Variable(variable),
        } if variable == name => GraphPattern::Join {
            left: Box::new(GraphPattern::Graph {
                inner: inner.clone(),
                name: graph.clone().into(),
            }),
            right: Box::new(GraphPattern::Values {
                variables: vec![name.clone()],
                bindings: vec![vec![Some(graph.clone().into())]],
            }),
        },
        GraphPattern::Join { left, right } => match (inside(left), inside(right)) {
            (None, None) => return None,
            (new_left, new_right) => GraphPattern::Join {
                left: new_left.unwrap_or_else(|| left.clone()),
                right: new_right.unwrap_or_else(|| right.clone()),
            },
        },
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => GraphPattern::LeftJoin {
            left: inside(left)?,
            right: right.clone(),
            expression: expression.clone(),
        },
        GraphPattern::Minus {
            left,
            right,
            unshared,
        } => GraphPattern::Minus {
            left: inside(left)?,
            right: right.clone(),
            unshared: unshared.clone(),
        },
        _ => return None,
    })
}

/// An empty basic graph pattern in a `GRAPH` group checks that the graph exists, and
/// binds its name.
fn checked(pattern: GraphPattern) -> GraphPattern {
    GraphPattern::Join {
        left: Box::new(pattern),
        right: Box::new(GraphPattern::Bgp {
            patterns: Vec::new(),
        }),
    }
}

/// The check for a fixed graph while variables are given. A join would add the given
/// values to its rows, also those that a subquery left out.
fn exists_beside(pattern: GraphPattern) -> GraphPattern {
    GraphPattern::Filter {
        inner: Box::new(pattern),
        expr: Expression::Exists(Box::new(GraphPattern::Bgp {
            patterns: Vec::new(),
        })),
    }
}

/// Whether every solution comes from a pattern that carries the graph name.
fn meets_graph(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::Bgp { .. } => true,
        GraphPattern::Path { path, .. } => !can_be_empty(path),
        GraphPattern::Join { left, right } => meets_graph(left) || meets_graph(right),
        GraphPattern::Union { left, right } => meets_graph(left) && meets_graph(right),
        GraphPattern::LeftJoin { left, .. } | GraphPattern::Minus { left, .. } => meets_graph(left),
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::ProjectWithSourceScope { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. } => meets_graph(inner),
        GraphPattern::Group {
            inner, variables, ..
        } => !variables.is_empty() && meets_graph(inner),
        _ => false,
    }
}

fn can_be_empty(path: &spargebra::algebra::PropertyPathExpression) -> bool {
    use spargebra::algebra::PropertyPathExpression as Path;
    match path {
        Path::NamedNode(_) | Path::NegatedPropertySet(_) => false,
        Path::Reverse(inner) | Path::OneOrMore(inner) => can_be_empty(inner),
        Path::Sequence(a, b) => can_be_empty(a) && can_be_empty(b),
        Path::Alternative(a, b) => can_be_empty(a) || can_be_empty(b),
        Path::ZeroOrMore(_) | Path::ZeroOrOne(_) => true,
    }
}

/// The question whether a graph name may go into the patterns of its group.
struct InPatterns<'a> {
    name: &'a Variable,
    /// RDFLib's evaluation order compares all rows of MINUS with each other, so one
    /// graph at a time is faster there.
    rdflib: bool,
}

impl InPatterns<'_> {
    /// Whether the graph name may go into the patterns of this group. A form that is not
    /// listed is not known to be safe.
    ///
    /// `known` tells that `name` has the graph name as its value already, as in an `EXISTS`
    /// whose solution binds it.
    fn fits(&self, pattern: &GraphPattern, known: bool) -> bool {
        let name = self.name;
        let unused = |pattern: &GraphPattern| known || !uses(pattern, name);
        // An expression sees the name if the solution binds it, not if only `GRAPH` does.
        let expression_fits = |expression: &Expression, solution: &GraphPattern| {
            let known = known || binds(solution, name);
            (known || !expression_uses(expression, name)) && self.exists_fit(expression, known)
        };
        match pattern {
            GraphPattern::Bgp { .. } | GraphPattern::Path { .. } | GraphPattern::Values { .. } => {
                true
            }
            GraphPattern::Join { left, right } | GraphPattern::Union { left, right } => {
                self.fits(left, known) && self.fits(right, known)
            }
            GraphPattern::LeftJoin {
                left,
                right,
                expression,
            } => {
                self.fits(left, known)
                    && self.fits(right, known)
                    && (binds(left, name) || unused(right))
                    && expression
                        .as_ref()
                        .is_none_or(|expression| expression_fits(expression, left))
            }
            GraphPattern::Filter { inner, expr } => {
                self.fits(inner, known) && expression_fits(expr, inner)
            }
            GraphPattern::Extend {
                inner,
                variable,
                expression,
            } => variable != name && self.fits(inner, known) && expression_fits(expression, inner),
            GraphPattern::Project { inner, variables }
            | GraphPattern::ProjectWithSourceScope {
                inner, variables, ..
            } => {
                // A name that the subquery uses but doesn't select is another variable.
                self.fits(inner, known && variables.contains(name))
                    && (variables.contains(name) || !uses(inner, name))
            }
            // Rows that differ only in an unbound name must stay apart.
            GraphPattern::Distinct { inner } | GraphPattern::Reduced { inner } => {
                self.fits(inner, known) && (unused(inner) || binds(inner, name))
            }
            GraphPattern::Group {
                inner,
                variables,
                aggregates,
            } => {
                !variables.is_empty()
                    && self.fits(inner, known)
                    && !variables.contains(name)
                    && !uses(inner, name)
                    && aggregates.iter().all(|(variable, aggregate)| {
                        variable != name
                            && match aggregate {
                                AggregateExpression::CountSolutions { .. } => true,
                                AggregateExpression::FunctionCall { expr, .. } => {
                                    !expression_uses(expr, name) && self.exists_fit(expr, false)
                                }
                            }
                    })
            }
            // The name is a shared variable of both sides then. That is harmless if they
            // share another variable in all rows.
            GraphPattern::Minus {
                left,
                right,
                unshared,
            } => {
                let mut shared = false;
                right.on_in_scope_variable(|variable| {
                    shared |= variable != name
                        && !unshared.contains(variable)
                        && binds(left, variable)
                        && binds(right, variable);
                });
                shared
                    && !self.rdflib
                    && !uses(right, name)
                    && self.fits(left, known)
                    && self.fits(right, known)
            }
            // Another group with its own graph: its rows don't depend on this name, unless
            // it uses the variable.
            GraphPattern::Graph { inner, .. } => !uses(inner, name) || self.fits(inner, known),
            _ => false,
        }
    }

    fn exists_fit(&self, expression: &Expression, known: bool) -> bool {
        every_exists(expression, &mut |pattern| self.fits(pattern, known))
    }
}

/// The rewriting of a group whose graph name goes into the patterns.
struct Rewrite<'a> {
    name: &'a Variable,
    /// Whether a part of the group checks that the graph exists.
    checks: Cell<bool>,
}

impl Rewrite<'_> {
    /// Rewrite a group that fits, so that the graph name reaches its rows: subqueries
    /// select it, groups have it as a key, and parts without a pattern of the graph check
    /// that the graph exists.
    fn group(&self, pattern: &GraphPattern, needed: bool) -> GraphPattern {
        let name = self.name;
        let rewrite = |pattern: &GraphPattern, needed| Box::new(self.group(pattern, needed));
        let selected = |variables: &[Variable]| {
            let mut variables = variables.to_vec();
            if !variables.contains(name) {
                variables.push(name.clone());
            }
            variables
        };
        match pattern {
            GraphPattern::Join { left, right } => {
                // One side that carries the name is enough.
                let right_carries = !meets_graph(left) && meets_graph(right);
                GraphPattern::Join {
                    left: rewrite(left, needed && !right_carries),
                    right: rewrite(right, needed && right_carries),
                }
            }
            GraphPattern::Union { left, right } => GraphPattern::Union {
                left: rewrite(left, needed),
                right: rewrite(right, needed),
            },
            // What is optional may depend on the graph, so its left side has to carry it.
            GraphPattern::LeftJoin {
                left,
                right,
                expression,
            } => GraphPattern::LeftJoin {
                left: rewrite(left, true),
                right: rewrite(right, false),
                expression: expression
                    .as_ref()
                    .map(|expression| self.exists(expression)),
            },
            GraphPattern::Minus {
                left,
                right,
                unshared,
            } => GraphPattern::Minus {
                left: rewrite(left, true),
                right: rewrite(right, false),
                unshared: unshared.clone(),
            },
            GraphPattern::Filter { inner, expr } => GraphPattern::Filter {
                inner: rewrite(inner, needed || has_exists(expr)),
                expr: self.exists(expr),
            },
            GraphPattern::Extend {
                inner,
                variable,
                expression,
            } => GraphPattern::Extend {
                inner: rewrite(inner, needed || has_exists(expression)),
                variable: variable.clone(),
                expression: self.exists(expression),
            },
            GraphPattern::Project { inner, variables } => GraphPattern::Project {
                inner: rewrite(inner, needed),
                variables: selected(variables),
            },
            GraphPattern::ProjectWithSourceScope {
                inner,
                variables,
                source_variables,
            } => GraphPattern::ProjectWithSourceScope {
                inner: rewrite(inner, needed),
                variables: selected(variables),
                source_variables: source_variables.clone(),
            },
            GraphPattern::Distinct { inner } => GraphPattern::Distinct {
                inner: rewrite(inner, true),
            },
            GraphPattern::Reduced { inner } => GraphPattern::Reduced {
                inner: rewrite(inner, true),
            },
            GraphPattern::Group {
                inner,
                variables,
                aggregates,
            } => GraphPattern::Group {
                inner: rewrite(inner, true),
                variables: selected(variables),
                aggregates: aggregates
                    .iter()
                    .map(|(variable, aggregate)| {
                        let aggregate = match aggregate {
                            AggregateExpression::FunctionCall {
                                name: function,
                                expr,
                                distinct,
                            } => AggregateExpression::FunctionCall {
                                name: function.clone(),
                                expr: self.exists(expr),
                                distinct: *distinct,
                            },
                            count => count.clone(),
                        };
                        (variable.clone(), aggregate)
                    })
                    .collect(),
            },
            leaf if needed && !meets_graph(leaf) => {
                self.checks.set(true);
                checked(leaf.clone())
            }
            GraphPattern::Bgp { patterns } if patterns.is_empty() => {
                self.checks.set(true);
                pattern.clone()
            }
            leaf => leaf.clone(),
        }
    }

    fn exists(&self, expression: &Expression) -> Expression {
        let mut expression = expression.clone();
        change_exists(&mut expression, &mut |pattern| {
            *pattern = self.group(pattern, false);
        });
        expression
    }
}

/// Whether every solution of the group itself binds the variable.
fn binds(pattern: &GraphPattern, name: &Variable) -> bool {
    match pattern {
        GraphPattern::Bgp { patterns } => patterns.iter().any(|triple| triple_uses(triple, name)),
        GraphPattern::Path {
            subject, object, ..
        } => term_uses(subject, name) || term_uses(object, name),
        GraphPattern::Values {
            variables,
            bindings,
        } => variables
            .iter()
            .position(|variable| variable == name)
            .is_some_and(|column| bindings.iter().all(|row| row[column].is_some())),
        GraphPattern::Join { left, right } => binds(left, name) || binds(right, name),
        GraphPattern::Union { left, right } => binds(left, name) && binds(right, name),
        GraphPattern::LeftJoin { left, .. } | GraphPattern::Minus { left, .. } => binds(left, name),
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner } => binds(inner, name),
        GraphPattern::Graph { inner, name: graph } => {
            matches!(graph, NamedNodePattern::Variable(graph) if graph == name)
                || binds(inner, name)
        }
        _ => false,
    }
}

fn triple_uses(triple: &TriplePattern, name: &Variable) -> bool {
    term_uses(&triple.subject, name)
        || matches!(&triple.predicate, NamedNodePattern::Variable(variable) if variable == name)
        || term_uses(&triple.object, name)
}

fn term_uses(term: &TermPattern, name: &Variable) -> bool {
    match term {
        TermPattern::Variable(variable) => variable == name,
        #[cfg(feature = "sparql-12")]
        TermPattern::Triple(triple) => triple_uses(triple, name),
        _ => false,
    }
}

/// Whether the variable occurs anywhere in the group, also where it is hidden.
fn uses(pattern: &GraphPattern, name: &Variable) -> bool {
    match pattern {
        GraphPattern::Bgp { .. } | GraphPattern::Path { .. } => binds(pattern, name),
        GraphPattern::Values { variables, .. } => variables.contains(name),
        GraphPattern::Join { left, right }
        | GraphPattern::Union { left, right }
        | GraphPattern::Minus { left, right, .. } => uses(left, name) || uses(right, name),
        #[cfg(feature = "sep-0006")]
        GraphPattern::Lateral { left, right } => uses(left, name) || uses(right, name),
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => {
            uses(left, name)
                || uses(right, name)
                || expression
                    .as_ref()
                    .is_some_and(|expression| expression_uses(expression, name))
        }
        GraphPattern::Filter { inner, expr } => uses(inner, name) || expression_uses(expr, name),
        GraphPattern::Extend {
            inner,
            variable,
            expression,
        } => variable == name || uses(inner, name) || expression_uses(expression, name),
        GraphPattern::Graph { inner, name: graph }
        | GraphPattern::Service {
            inner, name: graph, ..
        } => {
            matches!(graph, NamedNodePattern::Variable(graph) if graph == name) || uses(inner, name)
        }
        GraphPattern::OrderBy { inner, expression } => {
            uses(inner, name)
                || expression.iter().any(|order| match order {
                    OrderExpression::Asc(expression) | OrderExpression::Desc(expression) => {
                        expression_uses(expression, name)
                    }
                })
        }
        GraphPattern::Project { inner, variables }
        | GraphPattern::ProjectWithSourceScope {
            inner, variables, ..
        } => variables.contains(name) || uses(inner, name),
        GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. } => uses(inner, name),
        GraphPattern::Group {
            inner,
            variables,
            aggregates,
        } => {
            variables.contains(name)
                || uses(inner, name)
                || aggregates.iter().any(|(variable, aggregate)| {
                    variable == name
                        || matches!(aggregate, AggregateExpression::FunctionCall { expr, .. }
                            if expression_uses(expr, name))
                })
        }
    }
}

fn expression_uses(expression: &Expression, name: &Variable) -> bool {
    match expression {
        Expression::Variable(variable) | Expression::Bound(variable) => variable == name,
        Expression::Exists(pattern) => uses(pattern, name),
        expression => operands(expression)
            .into_iter()
            .any(|operand| expression_uses(operand, name)),
    }
}

fn has_exists(expression: &Expression) -> bool {
    !every_exists(expression, &mut |_| false)
}

fn every_exists(expression: &Expression, test: &mut impl FnMut(&GraphPattern) -> bool) -> bool {
    match expression {
        Expression::Exists(pattern) => test(pattern),
        expression => operands(expression)
            .into_iter()
            .all(|operand| every_exists(operand, test)),
    }
}

fn operands(expression: &Expression) -> Vec<&Expression> {
    match expression {
        Expression::NamedNode(_)
        | Expression::Literal(_)
        | Expression::Variable(_)
        | Expression::Bound(_)
        | Expression::Exists(_) => Vec::new(),
        Expression::Or(a, b)
        | Expression::And(a, b)
        | Expression::Equal(a, b)
        | Expression::SameTerm(a, b)
        | Expression::Greater(a, b)
        | Expression::GreaterOrEqual(a, b)
        | Expression::Less(a, b)
        | Expression::LessOrEqual(a, b)
        | Expression::Add(a, b)
        | Expression::Subtract(a, b)
        | Expression::Multiply(a, b)
        | Expression::Divide(a, b) => vec![a, b],
        Expression::UnaryPlus(a) | Expression::UnaryMinus(a) | Expression::Not(a) => vec![a],
        Expression::If(a, b, c) => vec![a, b, c],
        Expression::In(a, list) => std::iter::once(a.as_ref()).chain(list).collect(),
        Expression::Coalesce(list) | Expression::FunctionCall(_, list) => list.iter().collect(),
    }
}

fn change_exists(expression: &mut Expression, change: &mut impl FnMut(&mut GraphPattern)) {
    match expression {
        Expression::NamedNode(_)
        | Expression::Literal(_)
        | Expression::Variable(_)
        | Expression::Bound(_) => {}
        Expression::Exists(pattern) => change(pattern),
        Expression::Or(a, b)
        | Expression::And(a, b)
        | Expression::Equal(a, b)
        | Expression::SameTerm(a, b)
        | Expression::Greater(a, b)
        | Expression::GreaterOrEqual(a, b)
        | Expression::Less(a, b)
        | Expression::LessOrEqual(a, b)
        | Expression::Add(a, b)
        | Expression::Subtract(a, b)
        | Expression::Multiply(a, b)
        | Expression::Divide(a, b) => {
            change_exists(a, change);
            change_exists(b, change);
        }
        Expression::UnaryPlus(a) | Expression::UnaryMinus(a) | Expression::Not(a) => {
            change_exists(a, change);
        }
        Expression::If(a, b, c) => {
            change_exists(a, change);
            change_exists(b, change);
            change_exists(c, change);
        }
        Expression::In(a, list) => {
            change_exists(a, change);
            for expression in list {
                change_exists(expression, change);
            }
        }
        Expression::Coalesce(list) | Expression::FunctionCall(_, list) => {
            for expression in list {
                change_exists(expression, change);
            }
        }
    }
}
