//! Finds subqueries that give other rows in RDFLib, because it lets them see the row outside.
//!
//! Such a subquery uses a variable that it does not return, and a pattern before it gives a
//! variable of the same name a value. In SPARQL 1.1 (section 12) these are two variables.

use oxigraph::model::Variable;
use pyo3::prelude::*;
use spargebra::algebra::GraphPattern;
use spargebra::{GraphUpdateOperation, Query, SparqlParser};
use std::collections::BTreeSet;

// bounded: the variables that the text of one query mentions.
type Names<'a> = BTreeSet<&'a str>;

/// The variables that RDFLib can tie to a value outside a subquery that does not return them,
/// and whether such a subquery has a group. None for a text without them, or with an error.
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
        let mut found = TiedVariables::default();
        for pattern in patterns {
            found.look_in(pattern, &Names::new());
        }
        let names = found.names.into_iter().map(ToOwned::to_owned);
        Some((names.collect::<Vec<_>>(), found.in_aggregate)).filter(|(names, _)| !names.is_empty())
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

#[derive(Default)]
struct TiedVariables<'a> {
    names: Names<'a>,
    /// One of the subqueries has a group, so it needs the variable in GROUP BY too.
    in_aggregate: bool,
}

impl<'a> TiedVariables<'a> {
    fn look_in(&mut self, pattern: &'a GraphPattern, outside: &Names<'a>) {
        match pattern {
            GraphPattern::Join { left, right } => {
                self.look_in(left, outside);
                if is_joined_as_a_whole(left) || is_joined_as_a_whole(right) {
                    self.look_in(right, outside);
                } else {
                    self.look_in(right, &with_values_of(left, outside));
                }
            }
            GraphPattern::LeftJoin { left, right, .. } => {
                self.look_in(left, outside);
                self.look_in(right, &with_values_of(left, outside));
            }
            GraphPattern::Union { left, right } | GraphPattern::Minus { left, right, .. } => {
                self.look_in(left, outside);
                self.look_in(right, outside);
            }
            GraphPattern::Project { inner, variables }
            | GraphPattern::ProjectWithSourceScope {
                inner, variables, ..
            } => {
                let returned = variables
                    .iter()
                    .map(Variable::as_str)
                    .collect::<Names<'_>>();
                let known = self.names.len();
                inner.on_used_variable(|variable| {
                    let name = variable.as_str();
                    if outside.contains(name) && !returned.contains(name) {
                        self.names.insert(name);
                    }
                });
                self.in_aggregate |= self.names.len() > known && has_group(inner);
                self.look_in(inner, &(outside & &returned));
            }
            GraphPattern::Filter { inner, .. }
            | GraphPattern::Graph { inner, .. }
            | GraphPattern::Extend { inner, .. }
            | GraphPattern::OrderBy { inner, .. }
            | GraphPattern::Distinct { inner }
            | GraphPattern::Reduced { inner }
            | GraphPattern::Slice { inner, .. }
            | GraphPattern::Group { inner, .. } => self.look_in(inner, outside),
            _ => (),
        }
    }
}

/// RDFLib evaluates the sides of a join on their own if one has LIMIT, OFFSET or DISTINCT.
fn is_joined_as_a_whole(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::Slice { .. } | GraphPattern::Distinct { .. } => true,
        GraphPattern::Join { left, right }
        | GraphPattern::LeftJoin { left, right, .. }
        | GraphPattern::Union { left, right }
        | GraphPattern::Minus { left, right, .. } => {
            is_joined_as_a_whole(left) || is_joined_as_a_whole(right)
        }
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Graph { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::ProjectWithSourceScope { inner, .. }
        | GraphPattern::Group { inner, .. } => is_joined_as_a_whole(inner),
        _ => false,
    }
}

/// Does the subquery itself, not one inside it, have a group?
fn has_group(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::Group { .. } => true,
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. } => has_group(inner),
        _ => false,
    }
}

fn with_values_of<'a>(pattern: &'a GraphPattern, outside: &Names<'a>) -> Names<'a> {
    let mut names = outside.clone();
    pattern.on_in_scope_variable(|variable| {
        names.insert(variable.as_str());
    });
    names
}
