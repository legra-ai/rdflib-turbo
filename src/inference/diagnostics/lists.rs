//! List diagnostics observe each immutable round before new facts are published.

use std::collections::HashSet;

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

/// What was reported for two cells, so that each contradiction gets one message.
///
/// A cell can have several names of the same thing, and later rounds can add more. All of
/// them contradict in the same individual. Output-sized: one entry for each message.
#[derive(Default)]
pub(super) struct Reported(HashSet<Contradiction>);

#[derive(Eq, Hash, PartialEq)]
struct Contradiction {
    kind: Kind,
    left: Term,
    right: Term,
    /// The instance of two classes, or the subject and object of two properties.
    individual: Option<(Term, Option<Term>)>,
}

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

/// Report every individual in which any values of two cells contradict.
fn pair(
    data: &impl Graph,
    errors: &mut Diagnostics,
    reported: &mut Reported,
    left: &Cell,
    right: &Cell,
    kind: Kind,
) -> Result<()> {
    let mut report = |individual, message: &dyn Fn() -> String| {
        let new = reported.0.insert(Contradiction {
            kind,
            left: left.node.clone(),
            right: right.node.clone(),
            individual,
        });
        if new {
            errors.add(message());
        }
    };
    // Two different names say more in the message than one name twice, so they go first.
    for same in [false, true] {
        for one in &left.values {
            for two in right.values.iter().filter(|two| (one == *two) == same) {
                match kind {
                    Kind::Different => different(data, one, two, &mut report)?,
                    Kind::Properties => properties(data, one, two, &mut report)?,
                    Kind::Classes => classes(data, one, two, &mut report)?,
                }
            }
        }
    }
    Ok(())
}

type Report<'a> = dyn FnMut(Option<(Term, Option<Term>)>, &dyn Fn() -> String) + 'a;

fn different(data: &impl Graph, left: &Term, right: &Term, report: &mut Report<'_>) -> Result<()> {
    let same = iri(OWL, "sameAs");
    if left != right
        && (has(data, left, same.as_ref().into(), right)?
            || has(data, right, same.as_ref().into(), left)?)
    {
        report(None, &|| {
            format!(
                "'sameAs' and 'AllDifferent' cannot be used on the same subject-object pair: ({}, {})",
                text(left),
                text(right)
            )
        });
    }
    Ok(())
}

fn properties(data: &impl Graph, left: &Term, right: &Term, report: &mut Report<'_>) -> Result<()> {
    for quad in data.quads(None, Some(left.as_ref()), None) {
        let quad = quad?;
        let subject: Term = quad.subject;
        if has(data, &subject, right.as_ref(), &quad.object)? {
            report(Some((subject.clone(), Some(quad.object.clone()))), &|| {
                format!(
                    "Disjoint properties in an 'AllDisjointProperties' are not really disjoint: ({}, {},{}) and ({},{},{})",
                    text(&subject),
                    text(left),
                    text(&quad.object),
                    text(&subject),
                    text(right),
                    text(&quad.object)
                )
            });
        }
    }
    Ok(())
}

fn classes(data: &impl Graph, left: &Term, right: &Term, report: &mut Report<'_>) -> Result<()> {
    let predicate = iri(RDF, "type");
    for quad in data.quads(None, Some(predicate.as_ref().into()), Some(left.as_ref())) {
        let subject: Term = quad?.subject;
        if has(data, &subject, predicate.as_ref().into(), right)? {
            report(Some((subject.clone(), None)), &|| {
                format!(
                    "Disjoint classes {} and {} have a common individual {}",
                    text(left),
                    text(right),
                    text(&subject)
                )
            });
        }
    }
    Ok(())
}
