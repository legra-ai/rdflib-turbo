//! Which variables an expression of a group can see while variables are given.
//!
//! In that mode a join hands the row of its left side to its right side. An expression
//! in the right side must still not see a variable that only the left side has.

use crate::eval::InternalTuple;
use crate::outer_row::OuterValues;
use oxrdf::Variable;
use sparopt::algebra::{GraphPattern, GroundTermPattern, NamedNodePattern};
use std::rc::Rc;

/// The variables that a pattern can give a value, without those of its expressions.
pub(crate) fn variables_in_scope(pattern: &GraphPattern) -> Vec<Variable> {
    // bounded: the variables that the text of one query mentions.
    let mut variables = Vec::new();
    collect(pattern, &mut variables);
    variables.sort_unstable();
    variables.dedup();
    variables
}

/// The keys of the group that a condition, SELECT expression or ORDER BY works on.
pub(crate) fn group_keys(pattern: &GraphPattern) -> &[Variable] {
    match pattern {
        GraphPattern::Group { variables, .. } => variables,
        GraphPattern::Filter { inner, .. }
        | GraphPattern::RdfLibFilter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. } => group_keys(inner),
        _ => &[],
    }
}

/// The variables that some part of a pattern mentions without always giving them a value.
pub(crate) fn variables_without_certain_value(pattern: &GraphPattern) -> Vec<Variable> {
    // bounded: the variables that the text of one query mentions.
    let mut variables = Vec::new();
    collect_uncertain(pattern, &mut variables);
    variables.sort_unstable();
    variables.dedup();
    variables
}

fn collect_uncertain(pattern: &GraphPattern, variables: &mut Vec<Variable>) {
    let certain = certain_variables(pattern);
    variables.extend(
        variables_in_scope(pattern)
            .into_iter()
            .filter(|variable| !certain.contains(variable)),
    );
    match pattern {
        GraphPattern::Join { left, right, .. }
        | GraphPattern::LeftJoin { left, right, .. }
        | GraphPattern::Minus { left, right, .. } => {
            collect_uncertain(left, variables);
            collect_uncertain(right, variables);
        }
        #[cfg(feature = "sep-0006")]
        GraphPattern::Lateral { left, right } => {
            collect_uncertain(left, variables);
            collect_uncertain(right, variables);
        }
        GraphPattern::Union { inner } => {
            for inner in inner {
                collect_uncertain(inner, variables);
            }
        }
        GraphPattern::Extend { inner, .. }
        | GraphPattern::Filter { inner, .. }
        | GraphPattern::RdfLibFilter { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::Group { inner, .. } => collect_uncertain(inner, variables),
        GraphPattern::QuadPattern { .. }
        | GraphPattern::Path { .. }
        | GraphPattern::Graph { .. }
        | GraphPattern::Values { .. }
        | GraphPattern::Service { .. } => (),
    }
}

/// The variables that have a value in every solution of a pattern.
fn certain_variables(pattern: &GraphPattern) -> Vec<Variable> {
    match pattern {
        GraphPattern::QuadPattern { .. }
        | GraphPattern::Path { .. }
        | GraphPattern::Graph { .. } => variables_in_scope(pattern),
        GraphPattern::Join { left, right, .. } => {
            let mut variables = certain_variables(left);
            variables.extend(certain_variables(right));
            variables
        }
        #[cfg(feature = "sep-0006")]
        GraphPattern::Lateral { left, right } => {
            let mut variables = certain_variables(left);
            variables.extend(certain_variables(right));
            variables
        }
        GraphPattern::Union { inner } => inner
            .iter()
            .map(certain_variables)
            .reduce(|mut all, next| {
                all.retain(|variable| next.contains(variable));
                all
            })
            .unwrap_or_default(),
        GraphPattern::LeftJoin { left: inner, .. }
        | GraphPattern::Minus { left: inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::Filter { inner, .. }
        | GraphPattern::RdfLibFilter { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. } => certain_variables(inner),
        GraphPattern::Project { inner, variables }
        | GraphPattern::Group {
            inner, variables, ..
        } => {
            let mut certain = certain_variables(inner);
            certain.retain(|variable| variables.contains(variable));
            certain
        }
        GraphPattern::Values {
            variables,
            bindings,
        } => variables
            .iter()
            .enumerate()
            .filter(|(column, _)| bindings.iter().all(|row| row[*column].is_some()))
            .map(|(_, variable)| variable.clone())
            .collect(),
        GraphPattern::Service { .. } => Vec::new(),
    }
}

fn collect(pattern: &GraphPattern, variables: &mut Vec<Variable>) {
    match pattern {
        GraphPattern::QuadPattern {
            subject,
            predicate,
            object,
            graph_name,
        } => {
            collect_term(subject, variables);
            collect_name(Some(predicate), variables);
            collect_term(object, variables);
            collect_name(graph_name.as_ref(), variables);
        }
        GraphPattern::Path {
            subject,
            object,
            graph_name,
            ..
        } => {
            collect_term(subject, variables);
            collect_term(object, variables);
            collect_name(graph_name.as_ref(), variables);
        }
        GraphPattern::Graph { graph_name } => collect_name(Some(graph_name), variables),
        GraphPattern::Join { left, right, .. } | GraphPattern::LeftJoin { left, right, .. } => {
            collect(left, variables);
            collect(right, variables);
        }
        #[cfg(feature = "sep-0006")]
        GraphPattern::Lateral { left, right } => {
            collect(left, variables);
            collect(right, variables);
        }
        GraphPattern::Union { inner } => {
            for inner in inner {
                collect(inner, variables);
            }
        }
        GraphPattern::Extend {
            inner, variable, ..
        } => {
            collect(inner, variables);
            variables.push(variable.clone());
        }
        GraphPattern::Minus { left: inner, .. }
        | GraphPattern::Filter { inner, .. }
        | GraphPattern::RdfLibFilter { inner, .. }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. } => collect(inner, variables),
        GraphPattern::Service { name, inner, .. } => {
            collect_name(Some(name), variables);
            collect(inner, variables);
        }
        GraphPattern::Values {
            variables: names, ..
        }
        | GraphPattern::Project {
            variables: names, ..
        } => variables.extend(names.iter().cloned()),
        GraphPattern::Group {
            variables: names,
            aggregates,
            ..
        } => {
            variables.extend(names.iter().cloned());
            variables.extend(aggregates.iter().map(|(name, _)| name.clone()));
        }
    }
}

fn collect_name(name: Option<&NamedNodePattern>, variables: &mut Vec<Variable>) {
    if let Some(NamedNodePattern::Variable(name)) = name {
        variables.push(name.clone());
    }
}

fn collect_term(term: &GroundTermPattern, variables: &mut Vec<Variable>) {
    match term {
        GroundTermPattern::Variable(name) => variables.push(name.clone()),
        #[cfg(feature = "sparql-12")]
        GroundTermPattern::Triple(triple) => {
            collect_term(&triple.subject, variables);
            collect_name(Some(&triple.predicate), variables);
            collect_term(&triple.object, variables);
        }
        _ => (),
    }
}

/// Hides the variables of the entry row that a group does not mention.
pub(crate) struct GroupScope<T> {
    /// The sorted positions of the variables that the group can give a value.
    own: Rc<[usize]>,
    given: InternalTuple<T>,
    /// The variables without a view on the outer row of EXISTS, and that row.
    hidden: Option<(Rc<[usize]>, OuterValues<T>)>,
}

impl<T: Clone> GroupScope<T> {
    pub(crate) fn new(mut own: Vec<usize>, given: InternalTuple<T>) -> Self {
        own.sort_unstable();
        Self {
            own: own.into(),
            given,
            hidden: None,
        }
    }

    /// Hides these variables while the outer row of EXISTS has a value for them.
    pub(crate) fn hiding(self, positions: Rc<[usize]>, outer: OuterValues<T>) -> Self {
        Self {
            hidden: Some((positions, outer)),
            ..self
        }
    }

    fn hides(&self, index: usize) -> bool {
        self.hidden.as_ref().is_some_and(|(positions, outer)| {
            positions
                .iter()
                .position(|position| *position == index)
                .is_some_and(|place| outer.has(place))
        })
    }

    /// The row with which a group starts that has nothing from the outer one.
    pub(crate) fn given(&self) -> InternalTuple<T> {
        self.given.clone()
    }

    pub(crate) fn sees(&self, index: usize) -> bool {
        self.own.binary_search(&index).is_ok() || self.given.contains(index)
    }

    /// The values that the row has in the group, without those of the outer row.
    pub(crate) fn part_of(
        &self,
        row: &InternalTuple<T>,
        entry: &InternalTuple<T>,
    ) -> InternalTuple<T> {
        let mut visible = InternalTuple::with_capacity(row.capacity());
        for (index, value) in row.iter().enumerate() {
            if let Some(value) = value
                && (self.sees(index) || !entry.contains(index))
                && !self.hides(index)
            {
                visible.set(index, value);
            }
        }
        visible
    }

    /// The row as an expression of the group sees it, with every given variable.
    pub(crate) fn of(&self, row: &InternalTuple<T>, entry: &InternalTuple<T>) -> InternalTuple<T> {
        let mut visible = self.part_of(row, entry);
        for (index, value) in self.given.iter().enumerate() {
            if let Some(value) = value
                && !visible.contains(index)
            {
                visible.set(index, value);
            }
        }
        visible
    }

    /// Is this variable of the entry row one that the query was not given?
    pub(crate) fn has_outer(&self, entry: &InternalTuple<T>, index: usize) -> bool {
        entry.contains(index) && !self.given.contains(index)
    }
}

impl<T> Clone for GroupScope<T>
where
    T: Clone,
{
    fn clone(&self) -> Self {
        Self {
            own: Rc::clone(&self.own),
            given: self.given.clone(),
            hidden: self.hidden.clone(),
        }
    }
}
