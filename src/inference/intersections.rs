//! Indexed intersection candidates, preserving the original property-path semantics.
use std::collections::HashSet;

use oxigraph::model::*;

use super::backend::Graph;
use super::{OWL, Pending};
use crate::Result;
use crate::graph::{RDF, iri};

// This is rdf:rest*/rdf:first reachability, not strict RDF-list validation.
// Dangling, branching and cyclic paths give the members that they reach.
fn members(data: &impl Graph, head: &Term) -> Result<HashSet<Term>> {
    let first = iri(RDF, "first");
    let rest = iri(RDF, "rest");
    let mut seen = HashSet::from([head.clone()]);
    let mut pending = vec![head.clone()];
    let mut members = HashSet::new();
    while let Some(node) = pending.pop() {
        let subject = node.as_ref();
        for quad in data.quads(Some(subject), Some(first.as_ref().into()), None) {
            members.insert(quad?.object);
        }
        for quad in data.quads(Some(subject), Some(rest.as_ref().into()), None) {
            let next = quad?.object;
            if seen.insert(next.clone()) {
                pending.push(next);
            }
        }
    }
    Ok(members)
}

pub(super) fn additions(data: &impl Graph, additions: &mut Pending) -> Result<()> {
    let rdf_type = iri(RDF, "type");
    for intersection in data.quads(None, Some(iri(OWL, "intersectionOf").as_ref().into()), None) {
        let intersection = intersection?;
        let members = members(data, &intersection.object)?;
        // Any required member is a valid indexed seed. Without one nothing follows:
        // a missing list isn't an intersection that every typed subject satisfies.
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
