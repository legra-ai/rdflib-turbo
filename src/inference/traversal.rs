//! Stream full-Term indexed matches without retaining graph subjects or instances.

use std::collections::HashSet;

use oxigraph::model::*;

use super::backend::Graph;
use super::diagnostics::rdf_list::{Cell, RdfList};
use super::{OWL, Pending};
use crate::Result;
use crate::graph::{RDF, iri};

fn objects<'a>(
    data: &'a impl Graph,
    node: &'a Term,
    predicate: TermRef<'a>,
) -> impl Iterator<Item = Result<Term>> + 'a {
    data.quads(Some(node.as_ref()), Some(predicate), None)
        .map(|q| q.map(|q| q.object))
}

/// One start of a property chain, and the property that the whole chain stands for.
struct Chain<'a, G> {
    data: &'a G,
    list: &'a RdfList,
    property: &'a Term,
    start: &'a Term,
    // The cells with the nodes that they were reached at, for a list with alternatives:
    // these can lead to the same node in many ways. An ordinary list doesn't need it.
    seen: Option<HashSet<(usize, Term)>>,
}

impl<G: Graph> Chain<'_, G> {
    /// Go on after a step of this cell has reached the node.
    fn reached(&mut self, cell: &Cell, node: &Term, additions: &mut Pending) -> Result<()> {
        if cell.ends() {
            additions.push(
                self.data,
                GeneralizedQuad::new(
                    self.start.clone(),
                    self.property.clone(),
                    node.clone(),
                    GraphName::DefaultGraph,
                ),
            )?;
        }
        let (data, list) = (self.data, self.list);
        for index in list.next(cell) {
            if let Some(seen) = &mut self.seen
                && !seen.insert((index, node.clone()))
            {
                continue;
            }
            let next = &list.cells()[index];
            for step in &next.values {
                for value in objects(data, node, step.as_ref()) {
                    self.reached(next, &value?, additions)?;
                }
            }
        }
        Ok(())
    }
}

pub(super) fn chains(
    data: &impl Graph,
    additions: &mut Pending,
    integer_limit: usize,
) -> Result<()> {
    for quad in data.quads(
        None,
        Some(iri(OWL, "propertyChainAxiom").as_ref().into()),
        None,
    ) {
        let quad = quad?;
        let property = quad.subject;
        let list = RdfList::read(data, &quad.object, integer_limit)?;
        let Some(head) = list.complete() else {
            continue;
        };
        let alternatives = list.has_alternatives();
        for step in &head.values {
            for quad in data.quads(None, Some(step.as_ref()), None) {
                let quad = quad?;
                Chain {
                    data,
                    list: &list,
                    property: &property,
                    start: &quad.subject,
                    seen: alternatives.then(HashSet::new),
                }
                .reached(head, &quad.object, additions)?;
            }
        }
    }
    Ok(())
}

fn has_type(data: &impl Graph, node: &Term, class: &Term) -> Result<bool> {
    data.contains(GeneralizedQuadRef {
        subject: node.as_ref(),
        predicate: iri(RDF, "type").as_ref().into(),
        object: class.as_ref(),
        graph_name: GraphNameRef::DefaultGraph,
    })
}

fn shared_key(data: &impl Graph, left: &Term, right: &Term, key: &Term) -> Result<bool> {
    for value in objects(data, left, key.as_ref()) {
        let value = value?;
        if data.contains(GeneralizedQuadRef {
            subject: right.as_ref(),
            predicate: key.as_ref(),
            object: value.as_ref(),
            graph_name: GraphNameRef::DefaultGraph,
        })? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn keys(data: &impl Graph, additions: &mut Pending, integer_limit: usize) -> Result<()> {
    for quad in data.quads(None, Some(iri(OWL, "hasKey").as_ref().into()), None) {
        let quad = quad?;
        let list = RdfList::read(data, &quad.object, integer_limit)?;
        let Some(head) = list.complete() else {
            continue;
        };
        for first in &head.values {
            same_keys(data, additions, &quad.subject, &list, first)?;
        }
    }
    Ok(())
}

/// Equate the instances of a class that share this first key and the keys after it.
fn same_keys(
    data: &impl Graph,
    additions: &mut Pending,
    class: &Term,
    list: &RdfList,
    first: &Term,
) -> Result<()> {
    for member in data.quads(
        None,
        Some(iri(RDF, "type").as_ref().into()),
        Some(class.as_ref()),
    ) {
        let member = member?.subject;
        for value in objects(data, &member, first.as_ref()) {
            let value = value?;
            for candidate in data.quads(None, Some(first.as_ref()), Some(value.as_ref())) {
                let candidate = candidate?.subject;
                if candidate == member || !has_type(data, &candidate, class)? {
                    continue;
                }
                let same = list.accepts_rest(|cell| {
                    for key in &cell.values {
                        if shared_key(data, &member, &candidate, key)? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })?;
                if same {
                    additions.push(
                        data,
                        GeneralizedQuad::new(
                            member.clone(),
                            iri(OWL, "sameAs"),
                            candidate,
                            GraphName::DefaultGraph,
                        ),
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "traversal_tests.rs"]
mod tests;
