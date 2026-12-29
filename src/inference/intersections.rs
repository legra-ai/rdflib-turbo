//! Indexed intersection candidates, preserving the original property-path semantics.
use std::collections::{HashMap, HashSet};

use oxigraph::model::*;

use super::backend::Graph;
use super::{OWL, Pending};
use crate::Result;
use crate::graph::{RDF, iri};

/// Every member that rdf:rest* and rdf:first reach, or nothing for an incomplete list.
///
/// OWL 2 RL defines LIST as cells that each have rdf:first and rdf:rest, with rdf:nil
/// after the last one. Without such a path, unknown members can be missing. With more
/// than one path the members of all of them are needed.
fn members(data: &impl Graph, head: &Term) -> Result<Option<HashSet<Term>>> {
    let first = iri(RDF, "first");
    let rest = iri(RDF, "rest");
    let nil: Term = iri(RDF, "nil").into();
    // Whether every cell on some path to this one has rdf:first.
    let mut seen: HashMap<Term, bool> = HashMap::new();
    let mut pending = vec![(head.clone(), true)];
    let mut members = HashSet::new();
    let mut complete = false;
    while let Some((node, whole)) = pending.pop() {
        if node == nil || seen.get(&node).is_some_and(|before| *before || !whole) {
            continue;
        }
        let subject = node.as_ref();
        let mut filled = false;
        for quad in data.quads(Some(subject), Some(first.as_ref().into()), None) {
            members.insert(quad?.object);
            filled = true;
        }
        for quad in data.quads(Some(subject), Some(rest.as_ref().into()), None) {
            let next = quad?.object;
            complete |= whole && filled && next == nil;
            pending.push((next, whole && filled));
        }
        seen.insert(node, whole);
    }
    Ok(complete.then_some(members))
}

pub(super) fn additions(data: &impl Graph, additions: &mut Pending) -> Result<()> {
    let rdf_type = iri(RDF, "type");
    for intersection in data.quads(None, Some(iri(OWL, "intersectionOf").as_ref().into()), None) {
        let intersection = intersection?;
        // A missing or incomplete list says nothing about who is in the class.
        let Some(members) = members(data, &intersection.object)? else {
            continue;
        };
        // Any required member is a valid indexed seed.
        let Some(seed) = members.iter().next() else {
            continue;
        };
        for candidate in data.quads(None, Some(rdf_type.as_ref().into()), Some(seed.as_ref())) {
            let candidate = candidate?;
            let mut matches = true;
            for member in &members {
                if !data.contains(GeneralizedQuadRef {
                    subject: candidate.subject.as_ref(),
                    predicate: rdf_type.as_ref().into(),
                    object: member.as_ref(),
                    graph_name: GraphNameRef::DefaultGraph,
                })? {
                    matches = false;
                    break;
                }
            }
            if matches {
                additions.push(
                    data,
                    GeneralizedQuad::new(
                        candidate.subject,
                        rdf_type.clone(),
                        intersection.subject.clone(),
                        GraphName::DefaultGraph,
                    ),
                )?;
            }
        }
    }
    Ok(())
}
