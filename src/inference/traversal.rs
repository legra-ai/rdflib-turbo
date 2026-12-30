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

/// A node that a chain has reached after some cell, and the steps that are left there.
struct Reached<I> {
    node: Term,
    // Each way to go on: a next cell, and one of the properties in it.
    steps: Vec<(usize, usize)>,
    rows: Option<(usize, I)>,
}

/// Add what a chain gives from one statement of its first cell.
///
/// The steps are kept here and not on the call stack, because a chain can be very long.
fn follow(
    data: &impl Graph,
    list: &RdfList,
    head: &Cell,
    property: &Term,
    first: GeneralizedQuad,
    additions: &mut Pending,
) -> Result<()> {
    let start = first.subject;
    // The cells with the nodes that they were reached at. A list with alternatives can
    // lead to the same node in many ways; an ordinary list doesn't need this.
    let mut seen = list.has_alternatives().then(HashSet::new);
    let mut arrive = |cell: &Cell, node: Term| -> Result<Reached<_>> {
        if cell.ends() {
            additions.push(
                data,
                GeneralizedQuad::new(
                    start.clone(),
                    property.clone(),
                    node.clone(),
                    GraphName::DefaultGraph,
                ),
            )?;
        }
        let steps = list
            .next(cell)
            .filter(|next| {
                seen.as_mut()
                    .is_none_or(|seen| seen.insert((*next, node.clone())))
            })
            .flat_map(|next| (0..list.cells()[next].values.len()).map(move |value| (next, value)))
            .collect();
        Ok(Reached {
            node,
            steps,
            rows: None,
        })
    };
    // As long as the chain: one entry for each cell on the way to this node.
    let mut path = vec![arrive(head, first.object)?];
    while let Some(last) = path.last_mut() {
        let (cell, rows) = match &mut last.rows {
            Some(open) => open,
            closed => {
                let Some((cell, value)) = last.steps.pop() else {
                    path.pop();
                    continue;
                };
                let step = &list.cells()[cell].values[value];
                let rows = data.quads(Some(last.node.as_ref()), Some(step.as_ref()), None);
                closed.insert((cell, rows))
            }
        };
        let Some(row) = rows.next() else {
            last.rows = None;
            continue;
        };
        let reached = arrive(&list.cells()[*cell], row?.object)?;
        if !reached.steps.is_empty() {
            path.push(reached);
        }
    }
    Ok(())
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
        for step in &head.values {
            for first in data.quads(None, Some(step.as_ref()), None) {
                follow(data, &list, head, &property, first?, additions)?;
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
