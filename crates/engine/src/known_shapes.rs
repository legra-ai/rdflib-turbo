//! Which nodes of a shapes graph are shapes, for the parts of a program that name one.
use std::collections::BTreeSet;

use oxigraph::model::*;

use crate::compile::{Shape, shape_nodes};
use crate::components::Component;
use crate::constraints::Constraint;
use crate::graph::*;
use crate::{GraphRead, Result};

/// The parameters of the constraint components of SHACL 1.0, its advanced features and SHACL-JS,
/// and of SHACL 1.2. A node with one of them is a shape, also if no constraint follows from it,
/// as with `sh:uniqueLang false`, or if this engine does not evaluate it.
const PARAMETERS: &[&str] = &[
    "and",
    "class",
    "closed",
    "datatype",
    "disjoint",
    "equals",
    "expression",
    "flags",
    "hasValue",
    "ignoredProperties",
    "in",
    "js",
    "languageIn",
    "lessThan",
    "lessThanOrEquals",
    "maxCount",
    "maxExclusive",
    "maxInclusive",
    "maxLength",
    "maxListLength",
    "memberShape",
    "minCount",
    "minExclusive",
    "minInclusive",
    "minLength",
    "minListLength",
    "node",
    "nodeByExpression",
    "nodeKind",
    "not",
    "or",
    "pattern",
    "property",
    "qualifiedMaxCount",
    "qualifiedMinCount",
    "qualifiedValueShape",
    "qualifiedValueShapesDisjoint",
    "reificationRequired",
    "reifierShape",
    "rootClass",
    "singleLine",
    "someValue",
    "sparql",
    "subsetOf",
    "uniqueLang",
    "uniqueMembers",
    "uniqueValuesFor",
    "xone",
];

/// `sh:ShapeClass` is a subclass of the first by SHACL 1.2.
const SHAPE_CLASSES: [&str; 3] = ["NodeShape", "PropertyShape", "ShapeClass"];

/// Mark each rule condition and filter that refers to something that is no shape.
///
/// A shape is, by section 2.1 of SHACL, an instance of `sh:NodeShape` or
/// `sh:PropertyShape`, or it has a target or a parameter, or another shape
/// refers to it. SHACL 1.2 adds `sh:ShapeClass`, `sh:targetWhere` and more
/// parameters. pySHACL overlooks shapes that have only a parameter.
///
/// The draft of SHACL 1.2 also takes each value of `sh:condition` for a shape,
/// so a misspelled name would be a shape without constraints, and the rule
/// would apply to every node. That is an error here on purpose, as in pySHACL.
pub(crate) fn mark_unknown_shapes(
    store: &(impl GraphRead + ?Sized),
    shapes: &mut [Shape],
    components: &[Component],
) -> Result<()> {
    let mut used = BTreeSet::new();
    for shape in &*shapes {
        for rule in &shape.rules {
            used.extend(rule.conditions.iter().copied());
            for expression in rule.triple.iter().flatten() {
                expression.visit_filters(&mut |filter| _ = used.insert(filter));
            }
        }
        for constraint in &shape.constraints {
            if let Constraint::NodeExpression { expression, .. } = constraint {
                expression.visit_filters(&mut |filter| _ = used.insert(filter));
            }
        }
    }
    // Most of them say themselves that they are shapes. Only the others need a search.
    let mut unclear = Vec::new();
    for index in used {
        if !is_described(store, &shapes[index].node, components)? {
            unclear.push(index);
        }
    }
    if unclear.is_empty() {
        return Ok(());
    }
    let mut declared = shape_nodes(store, false, false)?;
    for kind in SHAPE_CLASSES {
        declared.extend(instances(store, &iri(SH, kind).into())?);
    }
    let mut unknown = vec![None; shapes.len()];
    for index in unclear {
        let node = &shapes[index].node;
        if !declared.contains(node) {
            unknown[index] = Some(node.clone());
        }
    }
    for shape in shapes {
        for rule in &mut shape.rules {
            rule.unknown_condition = rule.conditions.iter().any(|&c| unknown[c].is_some());
            for expression in rule.triple.iter_mut().flatten() {
                expression.mark_unknown_filters(&unknown);
            }
        }
        for constraint in &mut shape.constraints {
            if let Constraint::NodeExpression { expression, .. } = constraint {
                expression.mark_unknown_filters(&unknown);
            }
        }
    }
    Ok(())
}

/// Whether the node has a type of shape, `sh:targetWhere` or a parameter, or a
/// parameter of SHACL 1.2 that `shape_nodes` does not follow refers to it.
fn is_described(
    store: &(impl GraphRead + ?Sized),
    node: &Term,
    components: &[Component],
) -> Result<bool> {
    let types = objects(store, node, &iri(RDF, "type"))?;
    if SHAPE_CLASSES
        .iter()
        .any(|kind| types.contains(&iri(SH, kind).into()))
    {
        return Ok(true);
    }
    for name in PARAMETERS.iter().chain(&["targetWhere"]) {
        if !values(store, node, name)?.is_empty() {
            return Ok(true);
        }
    }
    for parameter in components.iter().flat_map(|c| &c.parameters) {
        if !objects(store, node, &parameter.declaration.path)?.is_empty() {
            return Ok(true);
        }
    }
    for name in ["reifierShape", "someValue"] {
        if !subjects(store, &iri(SH, name), Some(node))?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}
