//! Which variables make the comparison of values in a lazy join of RDFLib unreliable.
//!
//! The right side of a lazy join sees the values of the left row everywhere, also where SPARQL
//! gives a variable no value. `?y :p ?x { BIND(?y AS ?x) }` then makes another `?x` than
//! SPARQL, which has none there. So a row may only be left out for its values if no part of
//! the join uses a variable that can have a value only because of that.
use crate::algebra::LazyJoin;
use oxrdf::Variable;
use spargebra::algebra::{
    AggregateExpression, AggregateFunction, Expression, Function, GraphPattern, OrderExpression,
};
use spargebra::term::NamedNodePattern;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

type Variables<'a> = BTreeSet<&'a Variable>;

/// How often each name occurs in a pattern.
#[derive(Default)]
pub(crate) struct Names<'a> {
    counts: BTreeMap<&'a Variable, usize>, // bounded: the variables of one query.
    in_expressions: Variables<'a>,         // bounded: the same variables.
    changes: bool,
}

/// The names of the whole query. Most queries have no lazy join, so this waits for the first one.
pub(crate) struct QueryNames<'a> {
    pattern: &'a GraphPattern,
    names: OnceCell<Names<'a>>,
}

impl<'a> QueryNames<'a> {
    pub fn new(pattern: &'a GraphPattern) -> Self {
        Self {
            pattern,
            names: OnceCell::new(),
        }
    }

    fn count(&self, name: &Variable) -> Option<&usize> {
        let names = self.names.get_or_init(|| Names::of(self.pattern));
        names.counts.get(name)
    }
}

/// The variables that the expressions of these two patterns use, also inside EXISTS.
pub(crate) fn expression_variables(left: &GraphPattern, right: &GraphPattern) -> Vec<Variable> {
    let mut names = Names::of(left);
    names.add_pattern(right);
    names.in_expressions.into_iter().cloned().collect()
}

/// What makes the comparison of a join unreliable.
#[derive(Default)]
struct Unsafe<'a> {
    variables: Variables<'a>, // bounded: the variables of one query.
    /// Whether a part of the join sees every value of the outer row, whatever its name.
    always: bool,
    /// Whether a part can give something else the next time, such as `UUID()`.
    changes: bool,
    /// What only an OPTIONAL can give a value. What that finds depends on the outer row.
    optional: Variables<'a>, // bounded: the same variables.
}

/// Finds the unsafe variables of a join.
pub(crate) struct Safety<'a> {
    /// The names of the whole query, if it is known.
    pub query: Option<&'a QueryNames<'a>>,
    /// Whether the pattern still has its `GRAPH` groups. A prepared plan only has the graph of
    /// each statement, so there the name of a graph never counts as certain.
    pub has_graph_groups: bool,
}

impl<'a> Names<'a> {
    pub fn of(pattern: &'a GraphPattern) -> Self {
        let mut names = Self::default();
        names.add_pattern(pattern);
        names
    }

    fn add(&mut self, variable: &'a Variable) {
        *self.counts.entry(variable).or_default() += 1;
    }

    fn add_all(&mut self, variables: &'a [Variable]) {
        for variable in variables {
            self.add(variable);
        }
    }

    fn add_name(&mut self, name: &'a NamedNodePattern) {
        if let NamedNodePattern::Variable(variable) = name {
            self.add(variable);
        }
    }

    fn add_pattern(&mut self, pattern: &'a GraphPattern) {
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

    fn add_expression(&mut self, expression: &'a Expression) {
        parts(expression, &mut |part| match part {
            Part::Variable(variable) => {
                self.add(variable);
                self.in_expressions.insert(variable);
            }
            Part::Changes => self.changes = true,
            Part::Exists(pattern) => {
                self.add_pattern(pattern);
                self.in_expressions
                    .extend(Self::of(pattern).counts.into_keys());
            }
        });
    }
}

impl Safety<'_> {
    /// What a lazy join of these two sides can compare. See the fields of [`LazyJoin`].
    pub fn comparison(&self, left: &GraphPattern, right: &GraphPattern) -> LazyJoin {
        let mut found = Unsafe::default();
        let compared = self.check(left, &mut found);
        found.changes = false;
        found.optional.clear();
        let certain = self.check(right, &mut found);
        let given = compared.intersection(&certain).copied();
        let given = given
            .filter(|name| !found.always && !found.variables.contains(name))
            .cloned()
            .collect();
        LazyJoin {
            has_optional_values: !compared.is_disjoint(&found.optional),
            compared_variables: compared.into_iter().cloned().collect(),
            given_variables: (!found.changes).then_some(given),
            unsafe_variables: (!found.always)
                .then(|| found.variables.into_iter().cloned().collect()),
            optional_variables: Vec::new(), // bounded: empty.
            graph: None,
        }
    }

    /// Adds the unsafe variables of this pattern to `found`, and returns the variables that have
    /// a value in each of its rows.
    fn check<'p>(&self, pattern: &'p GraphPattern, found: &mut Unsafe<'p>) -> Variables<'p> {
        match pattern {
            GraphPattern::Bgp { .. } | GraphPattern::Path { .. } => {
                let mut certain = Variables::new(); // bounded: the variables of one pattern.
                pattern.on_in_scope_variable(|variable| {
                    certain.insert(variable);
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
                .map(|(_, variable)| variable)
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
                left.intersection(&right).copied().collect()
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
                right.on_in_scope_variable(|variable| {
                    if !left.contains(variable) {
                        found.optional.insert(variable);
                    }
                });
                both.extend(&left);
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
                    certain.insert(variable);
                }
                certain
            }
            GraphPattern::Graph { inner, name } => {
                // The variable gets its value outside the braces, not inside.
                let mut certain = self.check(inner, found);
                if let NamedNodePattern::Variable(variable) = name
                    && self.has_graph_groups
                {
                    certain.insert(variable);
                }
                certain
            }
            GraphPattern::Service {
                inner,
                name,
                silent,
            } => {
                found.changes = true;
                if let NamedNodePattern::Variable(variable) = name {
                    found.variables.insert(variable);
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
                    .copied()
                    .collect::<Variables<'_>>();
                for (variable, aggregate) in aggregates {
                    let counts = match aggregate {
                        AggregateExpression::CountSolutions { .. } => true,
                        AggregateExpression::FunctionCall { name, expr, .. } => {
                            self.check_expression(expr, &input, found);
                            // These depend on the order of the rows.
                            found.changes |= matches!(
                                name,
                                AggregateFunction::Sample
                                    | AggregateFunction::GroupConcat { .. }
                                    | AggregateFunction::Custom(_)
                            );
                            *name == AggregateFunction::Count
                        }
                    };
                    // Every other aggregate can have an error, and then there is no value.
                    if counts {
                        certain.insert(variable);
                    }
                }
                certain
            }
        }
    }

    fn check_expression<'p>(
        &self,
        expression: &'p Expression,
        certain: &Variables<'p>,
        found: &mut Unsafe<'p>,
    ) {
        parts(expression, &mut |part| match part {
            Part::Variable(variable) => {
                if !certain.contains(variable) {
                    found.variables.insert(variable);
                }
            }
            Part::Changes => found.changes = true,
            Part::Exists(pattern) => {
                let names = Names::of(pattern);
                found.changes |= names.changes;
                self.check_hidden(&names, |name| certain.contains(name), found);
            }
        });
    }

    /// Names that only occur inside a subquery, EXISTS or MINUS cannot get a value from outside.
    fn check_hidden<'p>(
        &self,
        inside: &Names<'p>,
        is_visible: impl Fn(&Variable) -> bool,
        found: &mut Unsafe<'p>,
    ) {
        for (name, count) in &inside.counts {
            let only_inside = || {
                self.query
                    .is_some_and(|query| query.count(name) == Some(count))
            };
            if !is_visible(name) && !only_inside() {
                found.variables.insert(name);
            }
        }
    }
}

fn ordered(order: &OrderExpression) -> &Expression {
    let (OrderExpression::Asc(expression) | OrderExpression::Desc(expression)) = order;
    expression
}

/// A registered function can do anything, but the casts of XML Schema are ours.
fn can_change(function: &Function) -> bool {
    match function {
        Function::Rand | Function::Uuid | Function::StrUuid | Function::BNode => true,
        Function::Custom(name) => !name
            .as_str()
            .starts_with("http://www.w3.org/2001/XMLSchema#"),
        _ => false,
    }
}

enum Part<'a> {
    Variable(&'a Variable),
    /// A function that can give another value the next time.
    Changes,
    Exists(&'a GraphPattern),
}

/// Visits every variable, every EXISTS and every function that can change in an expression.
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
            if let Expression::FunctionCall(function, _) = expression
                && can_change(function)
            {
                visit(Part::Changes);
            }
            for argument in arguments {
                parts(argument, visit);
            }
        }
    }
}
