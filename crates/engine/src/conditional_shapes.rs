//! Compile the explicitly selected Core 1.2 conditional-shape references.

use std::collections::{HashMap, HashSet};

use oxigraph::model::*;

use crate::graph::{RDFS, SH, instances, iri, objects, subject, values};
use crate::{GraphRead, Result};

pub(crate) fn discover(
    graph: &(impl GraphRead + ?Sized),
    nodes: &mut HashSet<Term>,
) -> Result<HashMap<Term, Vec<Term>>> {
    // bounded: compiler-owned schema identities, never DATA graph members.
    let node_shapes = instances(graph, &iri(SH, "NodeShape").into())?;
    let classes = instances(graph, &iri(RDFS, "Class").into())?;
    let mut class_shapes = node_shapes
        .intersection(&classes)
        .cloned()
        .collect::<HashSet<_>>();
    // ShapeClass is the built-in subclass of both roles, without an ontology import.
    class_shapes.extend(instances(graph, &iri(SH, "ShapeClass").into())?);
    let mut pending = nodes.iter().cloned().collect::<Vec<_>>();
    let mut result = HashMap::new();
    while let Some(node) = pending.pop() {
        if result.contains_key(&node) {
            continue;
        }
        let mut conditions = Vec::new();
        for condition in values(graph, &node, "condition")? {
            subject(&condition)?;
            conditions.push(condition.clone());
            if class_shapes.contains(&condition) {
                let mut ancestors = objects(graph, &condition, &iri(RDFS, "subClassOf"))?;
                let mut visited = HashSet::from([condition]);
                while let Some(ancestor) = ancestors.pop() {
                    if !visited.insert(ancestor.clone()) {
                        continue;
                    }
                    if class_shapes.contains(&ancestor) {
                        conditions.push(ancestor.clone());
                    }
                    ancestors.extend(objects(graph, &ancestor, &iri(RDFS, "subClassOf"))?);
                }
            }
        }
        for condition in &conditions {
            if nodes.insert(condition.clone()) {
                pending.push(condition.clone());
            }
        }
        result.insert(node, conditions);
    }
    Ok(result)
}
