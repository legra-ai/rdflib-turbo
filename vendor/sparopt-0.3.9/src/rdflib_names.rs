//! Which variables make the comparison of values in a lazy join of RDFLib unreliable.
//!
//! The right side of a lazy join sees the values of the left row everywhere, also where SPARQL
//! gives a variable no value. `?y :p ?x { BIND(?y AS ?x) }` then makes another `?x` than
//! SPARQL, which has none there. So a row may only be left out for its values if no part of
//! the join uses a variable that can have a value only because of that.
use crate::rdflib::Variables;
use oxrdf::Variable;
use spargebra::algebra::{
    AggregateExpression, AggregateFunction, Expression, GraphPattern, OrderExpression,
};
use spargebra::term::NamedNodePattern;
use std::collections::BTreeMap;

/// How often each name occurs in a pattern.
#[derive(Default)]
pub(crate) struct Names {
    counts: BTreeMap<Variable, usize>, // bounded: the variables of one query.
    in_expressions: Variables,         // bounded: the same variables.
}

/// The variables that the expressions of these two patterns use, also inside EXISTS.
pub(crate) fn expression_variables(left: &GraphPattern, right: &GraphPattern) -> Vec<Variable> {
    let mut names = Names::of(left);
    names.add_pattern(right);
    names.in_expressions.into_iter().collect()
}

/// What makes the comparison of a join unreliable.
#[derive(Default)]
struct Unsafe {
    variables: Variables, // bounded: the variables of one query.
    /// Whether a part of the join sees every value of the outer row, whatever its name.
    always: bool,
}

/// Finds the unsafe variables of a join.
pub(crate) struct Safety<'a> {
    /// The names of the whole query, if it is known.
    pub query: Option<&'a Names>,
    /// Whether the pattern still has its `GRAPH` groups. A prepared plan only has the graph of
    /// each statement, so there the name of a graph never counts as certain.
    pub has_graph_groups: bool,
}

impl Names {
    pub fn of(pattern: &GraphPattern) -> Self {
        let mut names = Self::default();
        names.add_pattern(pattern);
        names
    }

    fn add(&mut self, variable: &Variable) {
        *self.counts.entry(variable.clone()).or_default() += 1;
    }

    fn add_all(&mut self, variables: &[Variable]) {
        for variable in variables {
            self.add(variable);
        }
    }

    fn add_name(&mut self, name: &NamedNodePattern) {
        if let NamedNodePattern::Variable(variable) = name {
            self.add(variable);
        }
    }

    fn add_pattern(&mut self, pattern: &GraphPattern) {
        match pattern {
            GraphPattern::Bgp { .. } | GraphPattern::Path { .. } => {
                pattern.on_in_scope_variable(|variable| self.add(variable));
            }
            GraphPattern::Values { variables, .. } => self.add_all(variables),
            GraphPattern::Join { left, right }
            | GraphPattern::Union { left, right }
            | GraphPattern::Minus { left, right, .. } => {
                self.add_pattern(left);
                self.add_pattern(right);
            }
            #[cfg(feature = "sep-0006")]
            GraphPattern::Lateral { left, right } => {
                self.add_pattern(left);
                self.add_pattern(right);
            }
            GraphPattern::LeftJoin {
                left,
                right,
                expression,
            } => {
                self.add_pattern(left);
                self.add_pattern(right);
                if let Some(expression) = expression {
                    self.add_expression(expression);
                }
            }
            GraphPattern::Filter { inner, expr } => {
                self.add_pattern(inner);
                self.add_expression(expr);
            }
            GraphPattern::Extend {
                inner,
                variable,
                expression,
            } => {
                self.add_pattern(inner);
                self.add(variable);
                self.add_expression(expression);
            }
            GraphPattern::Graph { inner, name } | GraphPattern::Service { inner, name, .. } => {
                self.add_pattern(inner);
                self.add_name(name);
            }
            GraphPattern::Project { inner, variables }
            | GraphPattern::ProjectWithSourceScope {
                inner, variables, ..
            } => {
                self.add_pattern(inner);
                self.add_all(variables);
            }
            GraphPattern::Distinct { inner }
            | GraphPattern::Reduced { inner }
            | GraphPattern::Slice { inner, .. } => self.add_pattern(inner),
            GraphPattern::OrderBy { inner, expression } => {
                self.add_pattern(inner);
                for order in expression {
                    self.add_expression(ordered(order));
                }
            }
            GraphPattern::Group {
                inner,
                variables,
                aggregates,
            } => {
                self.add_pattern(inner);
                self.add_all(variables);
                for (variable, aggregate) in aggregates {
                    self.add(variable);
                    if let AggregateExpression::FunctionCall { expr, .. } = aggregate {
                        self.add_expression(expr);
                    }
                }
            }
        }
    }

    fn add_expression(&mut self, expression: &Expression) {
        parts(expression, &mut |part| match part {
            Part::Variable(variable) => {
                self.add(variable);
                self.in_expressions.insert(variable.clone());
            }
            Part::Exists(pattern) => {
                self.add_pattern(pattern);
                self.in_expressions
                    .extend(Self::of(pattern).counts.into_keys());
            }
        });
    }
}

impl Safety<'_> {
    /// The variables that a lazy join of these two sides can compare, because the left side
    /// itself has a value for them in every row. Then those that it uses without being certain
    /// that they have a value there: the comparison is only right if each of these has an
    /// initial value. `None` if it is never right.
    pub fn comparison(
        &self,
        left: &GraphPattern,
        right: &GraphPattern,
    ) -> (Vec<Variable>, Option<Vec<Variable>>) {
        let mut found = Unsafe::default();
        let compared = self.check(left, &mut found).into_iter().collect();
        self.check(right, &mut found);
        let unsafe_variables = (!found.always).then(|| found.variables.into_iter().collect());
        (compared, unsafe_variables)
    }

    /// Adds the unsafe variables of this pattern to `found`, and returns the variables that have
    /// a value in each of its rows.
    fn check(&self, pattern: &GraphPattern, found: &mut Unsafe) -> Variables {
        match pattern {
            GraphPattern::Bgp { .. } | GraphPattern::Path { .. } => {
                let mut certain = Variables::new(); // bounded: the variables of one pattern.
                pattern.on_in_scope_variable(|variable| {
                    certain.insert(variable.clone());
                });
                certain
            }
            GraphPattern::Values {
                variables,
                bindings,
            } => variables
                .iter()
                .enumerate()
                .filter(|(index, _)| bindings.iter().all(|row| row[*index].is_some()))
                .map(|(_, variable)| variable.clone())
                .collect(),
            GraphPattern::Join { left, right } => {
                let mut certain = self.check(left, found);
                certain.extend(self.check(right, found));
                certain
            }
            #[cfg(feature = "sep-0006")]
            GraphPattern::Lateral { left, right } => {
                // The right side is meant to see the left values, so its names are all in doubt.
                found.variables.extend(Names::of(right).counts.into_keys());
                self.check(left, found)
            }
            GraphPattern::Union { left, right } => {
                let left = self.check(left, found);
                let right = self.check(right, found);
                left.intersection(&right).cloned().collect()
            }
            GraphPattern::Minus { left, right, .. } => {
                let certain = self.check(left, found);
                // MINUS removes nothing if the sides share no variable with a value. But both
                // sides see the outer row, so there they always share its variables.
                if self.check(right, found).is_disjoint(&certain) {
                    found.always = true;
                }
                // MINUS compares the variables that both sides have, so also those that only the
                // outer row has a value for.
                self.check_hidden(&Names::of(right), |name| certain.contains(name), found);
                certain
            }
            GraphPattern::LeftJoin {
                left,
                right,
                expression,
            } => {
                let left = self.check(left, found);
                let mut both = self.check(right, found);
                both.extend(left.iter().cloned());
                if let Some(expression) = expression {
                    self.check_expression(expression, &both, found);
                }
                left
            }
            GraphPattern::Filter { inner, expr } => {
                let certain = self.check(inner, found);
                self.check_expression(expr, &certain, found);
                certain
            }
            GraphPattern::Extend {
                inner,
                variable,
                expression,
            } => {
                let mut certain = self.check(inner, found);
                self.check_expression(expression, &certain, found);
                let has_value = match expression {
                    Expression::NamedNode(_) | Expression::Literal(_) => true,
                    Expression::Variable(source) => certain.contains(source),
                    // An expression can have an error, and then there is no value.
                    _ => false,
                };
                if has_value {
                    certain.insert(variable.clone());
                }
                certain
            }
            GraphPattern::Graph { inner, name } => {
                // The variable gets its value outside the braces, not inside.
                let mut certain = self.check(inner, found);
                if let NamedNodePattern::Variable(variable) = name
                    && self.has_graph_groups
                {
                    certain.insert(variable.clone());
                }
                certain
            }
            GraphPattern::Service {
                inner,
                name,
                silent,
            } => {
                if let NamedNodePattern::Variable(variable) = name {
                    found.variables.insert(variable.clone());
                }
                let certain = self.check(inner, found);
                if *silent { Variables::new() } else { certain }
            }
            GraphPattern::Project { inner, variables }
            | GraphPattern::ProjectWithSourceScope {
                inner, variables, ..
            } => {
                let certain = self.check(inner, found);
                self.check_hidden(&Names::of(inner), |name| variables.contains(name), found);
                certain
                    .into_iter()
                    .filter(|variable| variables.contains(variable))
                    .collect()
            }
            GraphPattern::Distinct { inner }
            | GraphPattern::Reduced { inner }
            | GraphPattern::Slice { inner, .. } => self.check(inner, found),
            GraphPattern::OrderBy { inner, expression } => {
                let certain = self.check(inner, found);
                for order in expression {
                    self.check_expression(ordered(order), &certain, found);
                }
                certain
            }
            GraphPattern::Group {
                inner,
                variables,
                aggregates,
            } => {
                let input = self.check(inner, found);
                let mut certain = input
                    .iter()
                    .filter(|variable| variables.contains(variable))
                    .cloned()
                    .collect::<Variables>();
                for (variable, aggregate) in aggregates {
                    let counts = match aggregate {
                        AggregateExpression::CountSolutions { .. } => true,
                        AggregateExpression::FunctionCall { name, expr, .. } => {
                            self.check_expression(expr, &input, found);
                            *name == AggregateFunction::Count
                        }
                    };
                    // Every other aggregate can have an error, and then there is no value.
                    if counts {
                        certain.insert(variable.clone());
                    }
                }
                certain
            }
        }
    }

    fn check_expression(&self, expression: &Expression, certain: &Variables, found: &mut Unsafe) {
        parts(expression, &mut |part| match part {
            Part::Variable(variable) => {
                if !certain.contains(variable) {
                    found.variables.insert(variable.clone());
                }
            }
            Part::Exists(pattern) => {
                self.check_hidden(&Names::of(pattern), |name| certain.contains(name), found);
            }
        });
    }

    /// Names that only occur inside a subquery, EXISTS or MINUS cannot get a value from outside.
    fn check_hidden(
        &self,
        inside: &Names,
        is_visible: impl Fn(&Variable) -> bool,
        found: &mut Unsafe,
    ) {
        for (name, count) in &inside.counts {
            let only_inside = self
                .query
                .is_some_and(|query| query.counts.get(name) == Some(count));
            if !only_inside && !is_visible(name) {
                found.variables.insert(name.clone());
            }
        }
    }
}

fn ordered(order: &OrderExpression) -> &Expression {
    let (OrderExpression::Asc(expression) | OrderExpression::Desc(expression)) = order;
    expression
}

enum Part<'a> {
    Variable(&'a Variable),
    Exists(&'a GraphPattern),
}

/// Visits every variable and every EXISTS of an expression.
fn parts<'a>(expression: &'a Expression, visit: &mut impl FnMut(Part<'a>)) {
    match expression {
        Expression::Variable(variable) | Expression::Bound(variable) => {
            visit(Part::Variable(variable));
        }
        Expression::NamedNode(_) | Expression::Literal(_) => {}
        Expression::Exists(pattern) => visit(Part::Exists(pattern)),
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
            parts(a, visit);
            parts(b, visit);
        }
        Expression::UnaryPlus(inner) | Expression::UnaryMinus(inner) | Expression::Not(inner) => {
            parts(inner, visit);
        }
        Expression::If(a, b, c) => {
            parts(a, visit);
            parts(b, visit);
            parts(c, visit);
        }
        Expression::In(value, list) => {
            parts(value, visit);
            for item in list {
                parts(item, visit);
            }
        }
        Expression::Coalesce(arguments) | Expression::FunctionCall(_, arguments) => {
            for argument in arguments {
                parts(argument, visit);
            }
        }
    }
}
