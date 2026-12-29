//! List diagnostics observe each immutable round before new facts are published.

use oxigraph::model::*;

use super::collector::Diagnostics;
use super::loops::{LoopSearch, Reached};
use super::rdf_list::{ListWitnesses, RdfList};
use super::terms::{has, objects, text};
use crate::Result;
use crate::graph::{RDF, iri};
use crate::inference::OWL;
use crate::inference::backend::Graph;
use crate::inference::delta_rules::AddedStatements;

#[derive(Clone, Copy)]
enum Kind {
    Different,
    Properties,
    Classes,
}

pub(super) fn collect(
    data: &impl Graph,
    errors: &mut Diagnostics,
    witnesses: &ListWitnesses,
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
                    check(data, errors, RdfList::new(data, witnesses, head?)?, kind)?;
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
    list: RdfList<'_, impl Graph>,
    kind: Kind,
) -> Result<()> {
    let mut outer = list.cursor();
    for index in 0..list.len.saturating_sub(1) {
        let Some(left) = outer.next()? else {
            break;
        };
        let mut inner = outer.tail();
        // Every pair counts: OWL-RL 7.6.2 leaves out the last member of
        // AllDifferent and AllDisjointProperties, which is a bug (ADR 0095).
        for _ in index + 1..list.len {
            let Some(right) = inner.next()? else {
                break;
            };
            match kind {
                Kind::Different => {
                    let same = iri(OWL, "sameAs");
                    if left != right
                        && (has(data, &left, same.as_ref().into(), &right)?
                            || has(data, &right, same.as_ref().into(), &left)?)
                    {
                        errors.add(format!("'sameAs' and 'AllDifferent' cannot be used on the same subject-object pair: ({}, {})", text(&left), text(&right)));
                    }
                }
                Kind::Properties => properties(data, errors, &left, &right)?,
                Kind::Classes => classes(data, errors, &left, &right)?,
            }
        }
    }
    Ok(())
}

fn properties(
    data: &impl Graph,
    errors: &mut Diagnostics,
    left: &Term,
    right: &Term,
) -> Result<()> {
    for quad in data.quads(None, Some(left.as_ref()), None) {
        let quad = quad?;
        let subject: Term = quad.subject;
        if has(data, &subject, right.as_ref(), &quad.object)? {
            errors.add(format!(
                "Disjoint properties in an 'AllDisjointProperties' are not really disjoint: ({}, {},{}) and ({},{},{})",
                text(&subject), text(left), text(&quad.object), text(&subject), text(right), text(&quad.object)
            ));
        }
    }
    Ok(())
}

fn classes(data: &impl Graph, errors: &mut Diagnostics, left: &Term, right: &Term) -> Result<()> {
    let predicate = iri(RDF, "type");
    for quad in data.quads(None, Some(predicate.as_ref().into()), Some(left.as_ref())) {
        let subject: Term = quad?.subject;
        if has(data, &subject, predicate.as_ref().into(), right)? {
            errors.add(format!(
                "Disjoint classes {} and {} have a common individual {}",
                text(left),
                text(right),
                text(&subject)
            ));
        }
    }
    Ok(())
}
