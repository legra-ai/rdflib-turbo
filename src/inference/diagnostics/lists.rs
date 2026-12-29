//! List diagnostics observe each immutable round before new facts are published.

use std::collections::HashMap;

use oxigraph::model::*;

use super::collector::Diagnostics;
use super::loops::{LoopSearch, Reached};
use super::rdf_list::{Cell, RdfList};
use super::terms::{has, objects, text};
use crate::Result;
use crate::graph::{RDF, iri};
use crate::inference::OWL;
use crate::inference::backend::Graph;
use crate::inference::delta_rules::AddedStatements;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Kind {
    Different,
    Properties,
    Classes,
}

/// The values that a contradiction between two cells was reported for.
///
/// Later rounds can give the cells more values. Without this, one contradiction would
/// get a message for each of its names. Output-sized: only reported pairs of cells.
#[derive(Default)]
pub(super) struct Reported(HashMap<(Kind, Term, Term), (Term, Term)>);

pub(super) fn collect(
    data: &impl Graph,
    errors: &mut Diagnostics,
    reported: &mut Reported,
    integer_limit: usize,
) -> Result<()> {
    // bounded: three built-in declaration types and their two possible list properties.
    for (name, kind) in [
        ("AllDifferent", Kind::Different),
        ("AllDisjointProperties", Kind::Properties),
        ("AllDisjointClasses", Kind::Classes),
    ] {
        let class: Term = iri(OWL, name).into();
        for declaration in data.quads(
            None,
            Some(iri(RDF, "type").as_ref().into()),
            Some(class.as_ref()),
        ) {
            let node: Term = declaration?.subject;
            for property in ["members", "distinctMembers"] {
                if property == "distinctMembers" && !matches!(kind, Kind::Different) {
                    continue;
                }
                for head in objects(data, &node, &iri(OWL, property)) {
                    let list = RdfList::read(data, &head?, integer_limit)?;
                    check(data, errors, reported, &list, kind)?;
                }
            }
        }
    }
    Ok(())
}

/// Stop at a loop in a list that cls-int, cls-uni or cls-oo reads, as owlrl does.
///
/// These rules don't walk lists cell by cell, so a loop doesn't stop them by itself.
/// After the first round, only an added statement can bring a loop into such a list,
/// so a round reads only the cells behind its additions, not every list again.
pub(in crate::inference) fn reject_loops(
    data: &impl Graph,
    added: Option<&AddedStatements<'_>>,
    integer_limit: usize,
) -> Result<()> {
    // bounded: the three class axioms that have a list.
    let axioms = ["intersectionOf", "unionOf", "oneOf"].map(|name| iri(OWL, name));
    let search = LoopSearch::new(data, integer_limit);
    if let Some(added) = added {
        let rest = iri(RDF, "rest");
        let mut reached = Reached::default();
        let mut found = false;
        for quad in added.with_predicate(rest.as_ref().into()) {
            found = found || reached.loop_behind(&search, quad.subject.into_owned())?;
        }
        if !found {
            for axiom in &axioms {
                for quad in added.with_predicate(axiom.as_ref().into()) {
                    search.reject(&quad.object.into_owned())?;
                }
            }
            return Ok(());
        }
        // A loop is an error only in a list that one of these axioms has.
    }
    for axiom in &axioms {
        for quad in data.quads(None, Some(axiom.as_ref().into()), None) {
            search.reject(&quad?.object)?;
        }
    }
    Ok(())
}

fn check(
    data: &impl Graph,
    errors: &mut Diagnostics,
    reported: &mut Reported,
    list: &RdfList,
    kind: Kind,
) -> Result<()> {
    for (index, left) in list.cells().iter().enumerate() {
        // Every pair counts: OWL-RL 7.6.2 leaves out the last member of
        // AllDifferent and AllDisjointProperties, which is a bug (ADR 0095).
        for right in list.after(index) {
            pair(data, errors, reported, left, right, kind)?;
        }
    }
    Ok(())
}

/// Report two cells when any of their values contradict, once and in any order.
fn pair(
    data: &impl Graph,
    errors: &mut Diagnostics,
    reported: &mut Reported,
    left: &Cell,
    right: &Cell,
    kind: Kind,
) -> Result<()> {
    if let ([one], [two]) = (left.values.as_slice(), right.values.as_slice()) {
        if contradict(data, errors, kind, one, two)? {
            reported.add(kind, left, right, one, two);
        }
        return Ok(());
    }
    if let Some((one, two)) = reported.values(kind, left, right) {
        contradict(data, errors, kind, one, two)?;
        return Ok(());
    }
    // Two different names say more in the message than one name twice.
    for same in [false, true] {
        for one in &left.values {
            for two in &right.values {
                if (one == two) == same && contradict(data, errors, kind, one, two)? {
                    reported.add(kind, left, right, one, two);
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

impl Reported {
    fn add(&mut self, kind: Kind, left: &Cell, right: &Cell, one: &Term, two: &Term) {
        self.0
            .entry((kind, left.node.clone(), right.node.clone()))
            .or_insert_with(|| (one.clone(), two.clone()));
    }

    fn values(&self, kind: Kind, left: &Cell, right: &Cell) -> Option<&(Term, Term)> {
        if self.0.is_empty() {
            return None;
        }
        self.0.get(&(kind, left.node.clone(), right.node.clone()))
    }
}

/// Add the messages for two values, and say whether there were any.
fn contradict(
    data: &impl Graph,
    errors: &mut Diagnostics,
    kind: Kind,
    left: &Term,
    right: &Term,
) -> Result<bool> {
    match kind {
        Kind::Different => different(data, errors, left, right),
        Kind::Properties => properties(data, errors, left, right),
        Kind::Classes => classes(data, errors, left, right),
    }
}

fn different(
    data: &impl Graph,
    errors: &mut Diagnostics,
    left: &Term,
    right: &Term,
) -> Result<bool> {
    let same = iri(OWL, "sameAs");
    let found = left != right
        && (has(data, left, same.as_ref().into(), right)?
            || has(data, right, same.as_ref().into(), left)?);
    if found {
        errors.add(format!(
            "'sameAs' and 'AllDifferent' cannot be used on the same subject-object pair: ({}, {})",
            text(left),
            text(right)
        ));
    }
    Ok(found)
}

fn properties(
    data: &impl Graph,
    errors: &mut Diagnostics,
    left: &Term,
    right: &Term,
) -> Result<bool> {
    let mut found = false;
    for quad in data.quads(None, Some(left.as_ref()), None) {
        let quad = quad?;
        let subject: Term = quad.subject;
        if has(data, &subject, right.as_ref(), &quad.object)? {
            found = true;
            errors.add(format!(
                "Disjoint properties in an 'AllDisjointProperties' are not really disjoint: ({}, {},{}) and ({},{},{})",
                text(&subject), text(left), text(&quad.object), text(&subject), text(right), text(&quad.object)
            ));
        }
    }
    Ok(found)
}

fn classes(data: &impl Graph, errors: &mut Diagnostics, left: &Term, right: &Term) -> Result<bool> {
    let mut found = false;
    let predicate = iri(RDF, "type");
    for quad in data.quads(None, Some(predicate.as_ref().into()), Some(left.as_ref())) {
        let subject: Term = quad?.subject;
        if has(data, &subject, predicate.as_ref().into(), right)? {
            found = true;
            errors.add(format!(
                "Disjoint classes {} and {} have a common individual {}",
                text(left),
                text(right),
                text(&subject)
            ));
        }
    }
    Ok(found)
}
