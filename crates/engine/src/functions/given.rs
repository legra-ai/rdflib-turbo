//! Hand variables with a given value to every subquery of a query.
//!
//! SHACL joins these values to each basic graph pattern, so they hold in a subquery whether
//! or not it returns the variable. The evaluator only passes on what a projection lists.
use oxigraph::model::Variable;
use spargebra::algebra::{AggregateExpression, Expression, GraphPattern, OrderExpression};
use spargebra::term::NamedNodePattern;
use spargebra::{Query, SparqlParser, SparqlSyntaxError};

#[cfg(test)]
#[path = "given_tests.rs"]
mod tests;

/// Parse a query that may use the given variables beside an aggregate, without grouping by them.
///
/// The parser refuses to assign a variable that it knows as given. A query that assigns one is
/// valid SPARQL, so it is then parsed without them. Not the other way round: HAVING takes a
/// sample of a variable that is neither a key nor known as given.
pub(crate) fn parse(text: &str, given: &[Variable]) -> Result<Query, SparqlSyntaxError> {
    given
        .iter()
        .cloned()
        .fold(SparqlParser::new(), SparqlParser::with_external_variable)
        .parse_query(text)
        .or_else(|_| SparqlParser::new().parse_query(text))
}

/// Make variables whose values the caller supplies available in all scopes of the query.
pub(crate) fn project_bindings(query: &mut Query, bindings: &[Variable]) {
    let (Query::Select { pattern, .. }
    | Query::Ask { pattern, .. }
    | Query::Construct { pattern, .. }
    | Query::Describe { pattern, .. }) = query;
    let given = Given(bindings);
    given.pattern(pattern);
    given.outermost(pattern);
}

struct Given<'a>(&'a [Variable]);

impl Given<'_> {
    fn outermost(&self, pattern: &mut GraphPattern) {
        match pattern {
            GraphPattern::Project { variables, .. } => self.extend(variables, |_| true),
            GraphPattern::Distinct { inner }
            | GraphPattern::Reduced { inner }
            | GraphPattern::Slice { inner, .. }
            | GraphPattern::OrderBy { inner, .. } => self.outermost(inner),
            _ => {
                let mut variables = Vec::new();
                pattern.on_in_scope_variable(|v| variables.push(v.clone()));
                self.extend(&mut variables, |_| true);
                *pattern = GraphPattern::Project {
                    inner: Box::new(std::mem::take(pattern)),
                    variables,
                };
            }
        }
    }

    fn extend(&self, variables: &mut Vec<Variable>, wanted: impl Fn(&Variable) -> bool) {
        for variable in self.0 {
            if !variables.contains(variable) && wanted(variable) {
                variables.push(variable.clone());
            }
        }
    }

    fn expression(&self, expression: &mut Expression) {
        use Expression as E;
        match expression {
            E::Exists(pattern) => self.pattern(pattern),
            E::Or(a, b)
            | E::And(a, b)
            | E::Equal(a, b)
            | E::SameTerm(a, b)
            | E::Greater(a, b)
            | E::GreaterOrEqual(a, b)
            | E::Less(a, b)
            | E::LessOrEqual(a, b)
            | E::Add(a, b)
            | E::Subtract(a, b)
            | E::Multiply(a, b)
            | E::Divide(a, b) => {
                self.expression(a);
                self.expression(b);
            }
            E::In(a, list) => {
                self.expression(a);
                list.iter_mut().for_each(|item| self.expression(item));
            }
            E::UnaryPlus(a) | E::UnaryMinus(a) | E::Not(a) => self.expression(a),
            E::If(a, b, c) => {
                self.expression(a);
                self.expression(b);
                self.expression(c);
            }
            E::Coalesce(list) | E::FunctionCall(_, list) => {
                list.iter_mut().for_each(|item| self.expression(item));
            }
            E::NamedNode(_) | E::Literal(_) | E::Variable(_) | E::Bound(_) => (),
        }
    }

    fn pattern(&self, pattern: &mut GraphPattern) {
        use GraphPattern as G;
        match pattern {
            // A remote endpoint evaluates its own query.
            G::Bgp { .. } | G::Path { .. } | G::Values { .. } | G::Service { .. } => (),
            G::Join { left, right } | G::Union { left, right } | G::Lateral { left, right } => {
                self.pattern(left);
                self.pattern(right);
            }
            G::Minus {
                left,
                right,
                unshared,
            } => {
                // Read what the sides return before their projections are extended.
                unshared.extend(
                    self.0
                        .iter()
                        .filter(|variable| !(has(left, variable) && has(right, variable)))
                        .cloned(),
                );
                self.pattern(left);
                self.pattern(right);
            }
            G::LeftJoin {
                left,
                right,
                expression,
            } => {
                self.pattern(left);
                self.pattern(right);
                if let Some(expression) = expression {
                    self.expression(expression);
                }
            }
            G::Filter { expr, inner } => {
                self.expression(expr);
                self.pattern(inner);
            }
            G::Extend {
                inner, expression, ..
            } => {
                self.expression(expression);
                self.pattern(inner);
            }
            G::OrderBy { inner, expression } => {
                for order in expression {
                    let (OrderExpression::Asc(by) | OrderExpression::Desc(by)) = order;
                    self.expression(by);
                }
                self.pattern(inner);
            }
            G::Group {
                inner, aggregates, ..
            } => {
                for (_, aggregate) in aggregates {
                    if let AggregateExpression::FunctionCall { expr, .. } = aggregate {
                        self.expression(expr);
                    }
                }
                self.pattern(inner);
            }
            G::Project { inner, variables }
            | G::ProjectWithSourceScope {
                inner, variables, ..
            } => {
                self.extend(variables, |variable| !assigns(inner, variable));
                self.pattern(inner);
            }
            G::Graph { inner, .. }
            | G::Distinct { inner }
            | G::Reduced { inner }
            | G::Slice { inner, .. } => self.pattern(inner),
        }
    }
}

/// Whether this scope computes the variable itself: then the name is its own.
fn assigns(pattern: &GraphPattern, wanted: &Variable) -> bool {
    use GraphPattern as G;
    match pattern {
        G::Bgp { .. } | G::Path { .. } | G::Values { .. } => false,
        G::Service { name, inner, .. } => {
            matches!(name, NamedNodePattern::Variable(v) if v == wanted) || assigns(inner, wanted)
        }
        G::Join { left, right }
        | G::Union { left, right }
        | G::Lateral { left, right }
        | G::LeftJoin { left, right, .. } => assigns(left, wanted) || assigns(right, wanted),
        G::Extend {
            inner, variable, ..
        } => variable == wanted || assigns(inner, wanted),
        G::Group {
            inner,
            variables,
            aggregates,
        } => {
            aggregates.iter().any(|(variable, _)| variable == wanted)
                || (variables.contains(wanted) && assigns(inner, wanted))
        }
        G::Project { inner, variables }
        | G::ProjectWithSourceScope {
            inner, variables, ..
        } => variables.contains(wanted) && assigns(inner, wanted),
        G::Minus { left: inner, .. }
        | G::Filter { inner, .. }
        | G::Graph { inner, .. }
        | G::OrderBy { inner, .. }
        | G::Distinct { inner }
        | G::Reduced { inner }
        | G::Slice { inner, .. } => assigns(inner, wanted),
    }
}

/// Whether a solution of the pattern can have a value for the variable at all.
///
/// A subquery can list a variable to which its pattern never gives a value.
pub(crate) fn can_bind(pattern: &GraphPattern, wanted: &Variable) -> bool {
    use GraphPattern as G;
    match pattern {
        G::Bgp { .. } | G::Path { .. } | G::Values { .. } => {
            let mut found = false;
            pattern.on_in_scope_variable(|variable| found |= variable == wanted);
            found
        }
        G::Join { left, right }
        | G::Union { left, right }
        | G::Lateral { left, right }
        | G::LeftJoin { left, right, .. } => can_bind(left, wanted) || can_bind(right, wanted),
        G::Graph { name, inner } | G::Service { name, inner, .. } => {
            matches!(name, NamedNodePattern::Variable(v) if v == wanted) || can_bind(inner, wanted)
        }
        G::Extend {
            inner, variable, ..
        } => variable == wanted || can_bind(inner, wanted),
        G::Group {
            inner,
            variables,
            aggregates,
        } => {
            aggregates.iter().any(|(variable, _)| variable == wanted)
                || (variables.contains(wanted) && can_bind(inner, wanted))
        }
        G::Project { inner, variables }
        | G::ProjectWithSourceScope {
            inner, variables, ..
        } => variables.contains(wanted) && can_bind(inner, wanted),
        G::Minus { left: inner, .. }
        | G::Filter { inner, .. }
        | G::OrderBy { inner, .. }
        | G::Distinct { inner }
        | G::Reduced { inner }
        | G::Slice { inner, .. } => can_bind(inner, wanted),
    }
}

/// Whether a side of `MINUS` has the given variable, so that both sides can share it.
///
/// SHACL joins the values to each basic graph pattern, also to an empty one, such as in a group
/// with only a `FILTER` or `BIND`. So a side with a pattern of its own has all of them, and one
/// that is only a subquery has those that the subquery returns.
fn has(pattern: &GraphPattern, wanted: &Variable) -> bool {
    use GraphPattern as G;
    match pattern {
        G::Bgp { .. } | G::Path { .. } | G::Values { .. } | G::Service { .. } => true,
        G::Join { left, right }
        | G::Union { left, right }
        | G::Lateral { left, right }
        | G::LeftJoin { left, right, .. } => has(left, wanted) || has(right, wanted),
        G::Extend {
            inner, variable, ..
        } => variable == wanted || has(inner, wanted),
        G::Graph { name, inner } => {
            matches!(name, NamedNodePattern::Variable(_)) || has(inner, wanted)
        }
        // A subquery can list a variable that its own pattern does not have.
        G::Project { inner, variables }
        | G::ProjectWithSourceScope {
            inner, variables, ..
        } => variables.contains(wanted) && has(inner, wanted),
        // In pySHACL a group has the value of a given variable that it groups by.
        G::Group { variables, .. } => variables.contains(wanted),
        G::Minus { left: inner, .. }
        | G::Filter { inner, .. }
        | G::OrderBy { inner, .. }
        | G::Distinct { inner }
        | G::Reduced { inner }
        | G::Slice { inner, .. } => has(inner, wanted),
    }
}
