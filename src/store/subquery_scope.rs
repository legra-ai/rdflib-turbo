//! Finds subqueries that give other rows in RDFLib, because it lets them see the row outside.
//!
//! In SPARQL 1.1 (section 12) a subquery is evaluated on its own. RDFLib gives it the values of
//! the row outside, in `OPTIONAL` always and in a join if neither side has `LIMIT`, `OFFSET`,
//! `DISTINCT` or a join of its own. That changes the rows if the subquery hides such a variable or counts a limit.

use oxigraph::model::Variable;
use pyo3::prelude::*;
use spargebra::algebra::{AggregateExpression, Expression, GraphPattern, OrderExpression};
use spargebra::term::NamedNodePattern;
use spargebra::{GraphUpdateOperation, Query, SparqlParser};
use std::collections::BTreeSet;

// bounded: the variables that the text of one query mentions.
type Names<'a> = BTreeSet<&'a str>;

/// The variables that RDFLib would tie to the row outside a subquery of a query or update, and
/// whether returning them from the subquery gives RDFLib's rows.
#[pyfunction]
pub(super) fn tied_variables(py: Python<'_>, source: &str) -> Option<(Vec<String>, bool)> {
    if !can_have_subquery(source) {
        return None;
    }
    py.detach(|| {
        let query = SparqlParser::new().parse_query(source);
        let update = match query {
            Ok(_) => None,
            Err(_) => Some(SparqlParser::new().parse_update(source).ok()?),
        };
        let patterns = match (&query, &update) {
            (Ok(query), _) => vec![pattern_of(query)],
            (_, Some(update)) => update.operations.iter().filter_map(changed_by).collect(),
            _ => return None,
        };
        let mut search = Search {
            tied: Names::new(),
            needs_more: false,
            uncertain: Names::new(),
        };
        for pattern in patterns {
            search.look_in(pattern, &Names::new(), false);
        }
        let names = search.tied.iter().map(|name| (*name).to_owned()).collect();
        Some((names, !search.needs_more))
    })
}

/// A subquery starts with SELECT after the first brace. Most queries have none.
fn can_have_subquery(source: &str) -> bool {
    source.find('{').is_some_and(|brace| {
        source.as_bytes()[brace..]
            .windows(6)
            .any(|word| word.eq_ignore_ascii_case(b"select"))
    })
}

fn pattern_of(query: &Query) -> &GraphPattern {
    match query {
        Query::Select { pattern, .. }
        | Query::Construct { pattern, .. }
        | Query::Describe { pattern, .. }
        | Query::Ask { pattern, .. } => pattern,
    }
}

fn changed_by(operation: &GraphUpdateOperation) -> Option<&GraphPattern> {
    match operation {
        GraphUpdateOperation::DeleteInsert { pattern, .. } => Some(pattern),
        _ => None,
    }
}

struct Search<'a> {
    tied: Names<'a>,
    /// Returning the variables isn't enough for the rows of RDFLib.
    needs_more: bool,
    /// Variables outside a subquery that can have no value there.
    uncertain: Names<'a>,
}

impl<'a> Search<'a> {
    /// `outside` has the variables of the row outside, `limited` is for LIMIT and OFFSET around.
    fn look_in(&mut self, pattern: &'a GraphPattern, outside: &Names<'a>, limited: bool) {
        match pattern {
            GraphPattern::Join { left, right } => {
                self.look_in(left, outside, false);
                if is_evaluated_alone(left) || is_evaluated_alone(right) {
                    self.look_in(right, outside, false);
                } else {
                    let outside = self.with_row_of(left, outside);
                    self.look_in(right, &outside, false);
                }
            }
            GraphPattern::LeftJoin { left, right, .. } => {
                self.look_in(left, outside, false);
                // RDFLib forgets the row outside after a subquery that comes first.
                self.needs_more |= starts_with_subquery(right);
                let outside = self.with_row_of(left, outside);
                self.look_in(right, &outside, false);
            }
            GraphPattern::Slice { inner, .. } => self.look_in(inner, outside, true),
            GraphPattern::Distinct { inner } | GraphPattern::Reduced { inner } => {
                self.look_in(inner, outside, limited);
            }
            GraphPattern::Project { inner, variables }
            | GraphPattern::ProjectWithSourceScope {
                inner, variables, ..
            } => {
                let returned = variables.iter().map(Variable::as_str).collect();
                self.look_in_subquery(inner, &returned, outside, limited);
            }
            _ => {
                for inner in children(pattern) {
                    self.look_in(inner, outside, false);
                }
            }
        }
    }

    fn with_row_of(&mut self, left: &'a GraphPattern, outside: &Names<'a>) -> Names<'a> {
        let names = with_values_of(left, outside);
        self.uncertain
            .extend(with_values_of(left, &Names::new()).difference(&always_bound(left)));
        names
    }

    fn look_in_subquery(
        &mut self,
        inner: &'a GraphPattern,
        returned: &Names<'a>,
        outside: &Names<'a>,
        limited: bool,
    ) {
        let mut uses = Uses::new(limited || has_limit_or_distinct(inner));
        uses.in_pattern(inner);
        let bound = always_bound(inner);
        let simple = !limited && !has_limit_or_group(inner);
        for name in uses.all.intersection(outside) {
            let hidden = !returned.contains(name);
            // Returned, but the pattern can have a row without it.
            let missed = uses.checks.contains(name) && !bound.contains(name);
            if hidden || limited || missed {
                self.tied.insert(name);
                self.needs_more |=
                    !simple || !bound.contains(name) || self.uncertain.contains(name);
            }
        }
        self.look_in(inner, &(outside & returned), false);
    }
}

/// The variables of a subquery that RDFLib ties to the row outside.
/// `tests/test_subquery_scope_warning.py` checks each use against RDFLib.
struct Uses<'a> {
    all: Names<'a>,
    /// Those that matter in a row without the variable, as in `BOUND`, `EXISTS` and `OPTIONAL`.
    checks: Names<'a>,
    /// The order of the rows matters, as there is a limit.
    sorted: bool,
}

impl<'a> Uses<'a> {
    fn new(sorted: bool) -> Self {
        Self {
            all: Names::new(),
            checks: Names::new(),
            sorted,
        }
    }

    fn check(&mut self, name: &'a Variable) {
        self.all.insert(name.as_str());
        self.checks.insert(name.as_str());
    }

    fn in_pattern(&mut self, pattern: &'a GraphPattern) {
        match pattern {
            GraphPattern::Bgp { .. } | GraphPattern::Path { .. } | GraphPattern::Values { .. } => {
                pattern.on_in_scope_variable(|variable| {
                    self.all.insert(variable.as_str());
                });
                return;
            }
            GraphPattern::Minus { right, .. } | GraphPattern::LeftJoin { right, .. } => {
                right.on_in_scope_variable(|variable| self.check(variable));
            }
            GraphPattern::Filter { expr, .. } => self.in_condition(expr),
            GraphPattern::Graph {
                name: NamedNodePattern::Variable(name),
                ..
            }
            | GraphPattern::Service {
                name: NamedNodePattern::Variable(name),
                ..
            } => {
                self.all.insert(name.as_str());
            }
            GraphPattern::OrderBy { expression, .. } if self.sorted => {
                for order in expression {
                    let (OrderExpression::Asc(key) | OrderExpression::Desc(key)) = order;
                    self.in_value(key);
                }
            }
            GraphPattern::Group {
                inner,
                variables,
                aggregates,
            } => {
                for (_, aggregate) in aggregates {
                    if let AggregateExpression::FunctionCall { expr, .. } = aggregate {
                        self.in_value(expr);
                    }
                }
                let mut inner = &**inner;
                while let GraphPattern::Extend {
                    inner: next,
                    variable,
                    expression,
                } = inner
                    && variables.contains(variable)
                {
                    self.in_value(expression);
                    inner = next;
                }
            }
            _ => (),
        }
        for inner in children(pattern) {
            self.in_pattern(inner);
        }
    }

    /// RDFLib doesn't tie the variables of a comparison in a FILTER.
    fn in_condition(&mut self, expression: &'a Expression) {
        match expression {
            Expression::Equal(..)
            | Expression::Greater(..)
            | Expression::GreaterOrEqual(..)
            | Expression::Less(..)
            | Expression::LessOrEqual(..)
            | Expression::In(..) => (),
            Expression::Variable(variable) | Expression::Bound(variable) => self.check(variable),
            Expression::Exists(pattern) => {
                pattern.on_in_scope_variable(|variable| self.check(variable));
            }
            _ => each_part(expression, &mut |part| self.in_condition(part)),
        }
    }

    /// Every variable of an aggregate, a key of a group or an order counts.
    fn in_value(&mut self, expression: &'a Expression) {
        match expression {
            Expression::Variable(variable) | Expression::Bound(variable) => self.check(variable),
            Expression::Exists(_) => self.in_condition(expression),
            _ => each_part(expression, &mut |part| self.in_value(part)),
        }
    }
}

fn each_part<'a>(expression: &'a Expression, visit: &mut dyn FnMut(&'a Expression)) {
    match expression {
        Expression::NamedNode(_)
        | Expression::Literal(_)
        | Expression::Variable(_)
        | Expression::Bound(_)
        | Expression::Exists(_) => (),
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
        | Expression::Divide(a, b) => [a, b].into_iter().for_each(|part| visit(part)),
        Expression::If(a, b, c) => [a, b, c].into_iter().for_each(|part| visit(part)),
        Expression::UnaryPlus(part) | Expression::UnaryMinus(part) | Expression::Not(part) => {
            visit(part);
        }
        Expression::In(part, list) => {
            visit(part);
            list.iter().for_each(visit);
        }
        Expression::Coalesce(list) | Expression::FunctionCall(_, list) => {
            list.iter().for_each(visit);
        }
    }
}

/// The patterns directly inside a pattern, without those of expressions.
fn children(pattern: &GraphPattern) -> Vec<&GraphPattern> {
    match pattern {
        GraphPattern::Join { left, right }
        | GraphPattern::LeftJoin { left, right, .. }
        | GraphPattern::Union { left, right }
        | GraphPattern::Minus { left, right, .. } => vec![left, right],
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Graph { inner, .. }
        | GraphPattern::Service { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::ProjectWithSourceScope { inner, .. }
        | GraphPattern::Group { inner, .. } => vec![inner],
        _ => Vec::new(),
    }
}

/// RDFLib evaluates the sides of a join on their own if one has LIMIT, OFFSET, DISTINCT or a join.
fn is_evaluated_alone(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::Slice { .. } | GraphPattern::Distinct { .. } => true,
        // Triples beside each other are one pattern in RDFLib, also with paths.
        GraphPattern::Join { left, right } => !are_triples(left) || !are_triples(right),
        _ => children(pattern).into_iter().any(is_evaluated_alone),
    }
}

fn are_triples(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::Bgp { .. } | GraphPattern::Path { .. } => true,
        GraphPattern::Join { left, right } => are_triples(left) && are_triples(right),
        _ => false,
    }
}

fn has_limit_or_distinct(pattern: &GraphPattern) -> bool {
    matches!(
        pattern,
        GraphPattern::Slice { .. } | GraphPattern::Distinct { .. }
    ) || children(pattern).into_iter().any(has_limit_or_distinct)
}

fn starts_with_subquery(pattern: &GraphPattern) -> bool {
    let mut first = pattern;
    while let GraphPattern::Join { left, .. } | GraphPattern::LeftJoin { left, .. } = first {
        first = left;
    }
    !std::ptr::eq(first, pattern)
        && matches!(
            first,
            GraphPattern::Project { .. }
                | GraphPattern::ProjectWithSourceScope { .. }
                | GraphPattern::Slice { .. }
                | GraphPattern::Distinct { .. }
        )
}

fn has_limit_or_group(pattern: &GraphPattern) -> bool {
    matches!(
        pattern,
        GraphPattern::Slice { .. } | GraphPattern::Group { .. }
    ) || children(pattern).into_iter().any(has_limit_or_group)
}

/// The variables that have a value in every row of a pattern, before a group.
fn always_bound(pattern: &GraphPattern) -> Names<'_> {
    match pattern {
        GraphPattern::Bgp { .. } | GraphPattern::Path { .. } => {
            with_values_of(pattern, &Names::new())
        }
        GraphPattern::Values {
            variables,
            bindings,
        } => (variables.iter().enumerate())
            .filter(|(column, _)| bindings.iter().all(|row| row[*column].is_some()))
            .map(|(_, variable)| variable.as_str())
            .collect(),
        GraphPattern::Join { left, right } => &always_bound(left) | &always_bound(right),
        GraphPattern::Union { left, right } => &always_bound(left) & &always_bound(right),
        GraphPattern::LeftJoin { left, .. } | GraphPattern::Minus { left, .. } => {
            always_bound(left)
        }
        GraphPattern::Project { inner, variables }
        | GraphPattern::ProjectWithSourceScope {
            inner, variables, ..
        } => {
            let returned = variables.iter().map(Variable::as_str).collect();
            &always_bound(inner) & &returned
        }
        GraphPattern::Graph { inner, .. }
        | GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::Group { inner, .. } => always_bound(inner),
        _ => Names::new(),
    }
}

fn with_values_of<'a>(pattern: &'a GraphPattern, outside: &Names<'a>) -> Names<'a> {
    let mut names = outside.clone();
    pattern.on_in_scope_variable(|variable| {
        names.insert(variable.as_str());
    });
    names
}
