//! Indexed candidates for cls-int1: instances of each member of one complete list.
use oxigraph::model::*;

use super::backend::Graph;
use super::diagnostics::rdf_list::RdfList;
use super::{OWL, Pending};
use crate::Result;
use crate::graph::{RDF, iri};

pub(super) fn additions(
    data: &impl Graph,
    additions: &mut Pending,
    integer_limit: usize,
) -> Result<()> {
    let rdf_type = iri(RDF, "type");
    for intersection in data.quads(None, Some(iri(OWL, "intersectionOf").as_ref().into()), None) {
        let intersection = intersection?;
        let list = RdfList::read(data, &intersection.object, integer_limit)?;
        // A missing or incomplete list says nothing about who is in the class.
        let Some(head) = list.complete() else {
            continue;
        };
        // Every list from this head has one of these values, so they are indexed seeds.
        for seed in &head.values {
            for candidate in data.quads(None, Some(rdf_type.as_ref().into()), Some(seed.as_ref())) {
                let candidate = candidate?.subject;
                let matches = list.accepts_rest(|cell| {
                    for member in &cell.values {
                        if data.contains(GeneralizedQuadRef {
                            subject: candidate.as_ref(),
                            predicate: rdf_type.as_ref().into(),
                            object: member.as_ref(),
                            graph_name: GraphNameRef::DefaultGraph,
                        })? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })?;
                if matches {
                    additions.push(
                        data,
                        GeneralizedQuad::new(
                            candidate,
                            rdf_type.clone(),
                            intersection.subject.clone(),
                            GraphName::DefaultGraph,
                        ),
                    )?;
                }
            }
        }
    }
    Ok(())
}
