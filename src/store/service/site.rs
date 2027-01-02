//! The next `SERVICE` to ask, and the pattern whose solutions its answers must fit.

use oxigraph::model::Variable;
use spargebra::algebra::{AggregateExpression, Expression, GraphPattern, OrderExpression};
use spargebra::term::NamedNodePattern;

use super::envelope::{Mentions, Settled};
use super::pattern::{Node, PatternExt};

/// A `SERVICE` without an answer yet.
#[derive(Clone)]
pub(super) struct Site {
    /// Its name in the algebra.
    pub id: String,
    /// What it asks.
    pub inner: GraphPattern,
    /// A pattern without open services. A solution of the service matters only if it
    /// joins with a solution of this pattern. `None` if every solution may matter.
    pub context: Option<GraphPattern>,
}

impl Site {
    /// Find the first open service of a pattern.
    pub(super) fn find(
        pattern: &GraphPattern,
        given: Option<GraphPattern>,
        open: &dyn Fn(&str) -> bool,
    ) -> Option<Self> {
        Search {
            open,
            mentions: Mentions::new(pattern, given.as_ref()),
        }
        .pattern(
            pattern,
            Context {
                pattern: given.clone(),
                given,
                ..Context::default()
            },
        )
    }

    /// The variables whose values the service gets: both sides always bind them.
    pub(super) fn keys(&self) -> Vec<Variable> {
        self.context
            .as_ref()
            .map(PatternExt::certain_variables)
            .unwrap_or_default()
            .intersection(&self.inner.certain_variables())
            .cloned()
            .collect()
    }

    /// Whether the context has solutions that depend on the data.
    pub(super) fn reads_data(&self) -> bool {
        self.context.as_ref().is_some_and(|context| {
            context.any(false, &|node| match node {
                Node::Pattern(GraphPattern::Bgp { patterns }) => !patterns.is_empty(),
                Node::Pattern(GraphPattern::Path { .. } | GraphPattern::Graph { .. }) => true,
                _ => false,
            })
        })
    }
}

/// What must hold for a solution at the current place of the search.
#[derive(Clone, Default)]
struct Context {
    /// Bindings from the caller, which hold everywhere.
    given: Option<GraphPattern>,
    pattern: Option<GraphPattern>,
    filters: Vec<Expression>,
    graph: Option<NamedNodePattern>,
    /// Whether the variable of that graph is not bound yet where a solution is used, so
    /// that one with another value counts there too.
    graph_is_open: bool,
}

impl Context {
    fn with_operand(mut self, operand: Option<&GraphPattern>) -> Self {
        let Some(operand) = operand else {
            return self;
        };
        let operand = match &self.graph {
            // A solution from another graph than the one that the variable gets can count.
            Some(NamedNodePattern::Variable(_)) if self.graph_is_open => GraphPattern::Project {
                variables: operand.certain_variables().into_iter().collect(),
                inner: Box::new(GraphPattern::Graph {
                    name: Variable::new_unchecked("the graph of a group").into(),
                    inner: Box::new(operand.clone()),
                }),
            },
            Some(name) => GraphPattern::Graph {
                name: name.clone(),
                inner: Box::new(operand.clone()),
            },
            None => operand.clone(),
        };
        self.pattern = Some(match self.pattern.take() {
            Some(pattern) => GraphPattern::Join {
                left: Box::new(pattern),
                right: Box::new(operand),
            },
            None => operand,
        });
        self
    }

    /// The filter of a group, whose values can also come from outside if the group gives none.
    fn with_filter(mut self, filter: &Expression, group: &GraphPattern) -> Self {
        if let Expression::And(left, right) = filter {
            return self.with_filter(left, group).with_filter(right, group);
        }
        if filter.is_settled_by(group) {
            self.filters.push(filter.clone());
        }
        self
    }

    /// The graph and the caller's bindings hold: nothing else may be assumed of a solution.
    fn anything(&self) -> Self {
        Self {
            given: self.given.clone(),
            pattern: self.given.clone(),
            filters: Vec::new(),
            graph: self.graph.clone(),
            graph_is_open: true,
        }
    }

    /// What holds on the right of an OPTIONAL with this pattern on its left.
    ///
    /// A solution there that only fails to join with the context, or a filter on it, must
    /// stay: without it, the one on the left would count as unmatched.
    fn optional(&self, left: Option<&GraphPattern>) -> Self {
        let mut context = self.anything().with_operand(left);
        context.filters.clone_from(&self.filters);
        context.pattern = context.clone().into_pattern();
        context.filters.clear();
        context
    }

    /// Other variables with the same name are inside a projection.
    fn projected(self, variables: &[Variable]) -> Self {
        let project = |pattern: GraphPattern| {
            let certain = pattern.certain_variables();
            GraphPattern::Project {
                variables: variables
                    .iter()
                    .filter(|variable| certain.contains(variable))
                    .cloned()
                    .collect(),
                inner: Box::new(pattern),
            }
        };
        Self {
            given: self.given.map(project),
            pattern: self.pattern.map(project),
            filters: Vec::new(),
            graph: self.graph,
            graph_is_open: true,
        }
    }

    /// The pattern with each filter that has the same value on its solutions.
    fn into_pattern(self) -> Option<GraphPattern> {
        let pattern = self.pattern?;
        // bounded: the filters in the text of a statement.
        let filters: Vec<Expression> = self
            .filters
            .into_iter()
            .filter(|filter| filter.is_settled_by(&pattern))
            .collect();
        Some(
            filters
                .into_iter()
                .fold(pattern, |inner, expr| GraphPattern::Filter {
                    expr,
                    inner: Box::new(inner),
                }),
        )
    }
}

struct Search<'a> {
    open: &'a dyn Fn(&str) -> bool,
    mentions: Mentions,
}

impl Search<'_> {
    fn is_open(&self, pattern: &GraphPattern) -> bool {
        pattern.any(false, &|node| {
            matches!(node, Node::Pattern(GraphPattern::Service {
                name: NamedNodePattern::NamedNode(name),
                ..
            }) if (self.open)(name.as_str()))
        })
    }

    fn pattern(&self, pattern: &GraphPattern, context: Context) -> Option<Site> {
        if !self.is_open(pattern) {
            return None;
        }
        match pattern {
            GraphPattern::Service {
                name: NamedNodePattern::NamedNode(name),
                inner,
                ..
            } => Some(Site {
                id: name.as_str().to_owned(),
                inner: inner.as_ref().clone(),
                context: context.into_pattern(),
            }),
            GraphPattern::Join { left, right } => {
                let for_left = if self.is_open(right) {
                    context.clone()
                } else {
                    context
                        .clone()
                        .with_operand(self.mentions.envelope(right).as_ref())
                };
                self.pattern(left, for_left).or_else(|| {
                    self.pattern(
                        right,
                        context.with_operand(self.mentions.envelope(left).as_ref()),
                    )
                })
            }
            GraphPattern::Union { left, right } => self
                .pattern(left, context.clone())
                .or_else(|| self.pattern(right, context)),
            GraphPattern::LeftJoin {
                left,
                right,
                expression,
            } => {
                let for_right = context.optional(self.mentions.envelope(left).as_ref());
                let anything = context.anything();
                self.pattern(left, context)
                    .or_else(|| self.pattern(right, for_right))
                    .or_else(|| self.expressions(expression.iter(), &anything))
            }
            GraphPattern::Minus { left, right, .. } => {
                let anything = context.anything();
                self.pattern(left, context)
                    .or_else(|| self.pattern(right, anything))
            }
            GraphPattern::Filter { expr, inner } => {
                let anything = context.anything();
                self.pattern(inner, context.with_filter(expr, inner))
                    .or_else(|| self.expressions([expr], &anything))
            }
            GraphPattern::Extend {
                inner, expression, ..
            } => {
                let anything = context.anything();
                self.pattern(inner, context)
                    .or_else(|| self.expressions([expression], &anything))
            }
            GraphPattern::Graph { name, inner } => self.pattern(
                inner,
                Context {
                    graph: Some(name.clone()),
                    graph_is_open: false,
                    ..context
                },
            ),
            GraphPattern::Project { inner, variables }
            | GraphPattern::ProjectWithSourceScope {
                inner, variables, ..
            } => self.pattern(inner, context.projected(variables)),
            GraphPattern::Distinct { inner } | GraphPattern::Reduced { inner } => {
                self.pattern(inner, context)
            }
            GraphPattern::OrderBy { inner, expression } => {
                let anything = context.anything();
                self.pattern(inner, context).or_else(|| {
                    let values = expression.iter().map(|order| match order {
                        OrderExpression::Asc(value) | OrderExpression::Desc(value) => value,
                    });
                    self.expressions(values, &anything)
                })
            }
            // Fewer solutions inside a limit or a group change the others.
            _ => pattern.parts().into_iter().find_map(|part| match part {
                Node::Pattern(inner) => self.pattern(inner, context.anything()),
                Node::Expression(expression) => self.expressions([expression], &context),
                Node::Aggregate(AggregateExpression::FunctionCall { expr, .. }) => {
                    self.expressions([expr], &context)
                }
                Node::Aggregate(_) => None,
            }),
        }
    }

    /// Services inside an `EXISTS`.
    fn expressions<'e>(
        &self,
        expressions: impl IntoIterator<Item = &'e Expression>,
        context: &Context,
    ) -> Option<Site> {
        let mut site = None;
        for expression in expressions {
            expression.walk(&mut |inner| {
                if let Expression::Exists(pattern) = inner
                    && site.is_none()
                {
                    site = self.pattern(pattern, context.anything());
                }
            });
        }
        site
    }
}
