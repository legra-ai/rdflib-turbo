//! Which nodes of a shapes graph are shapes, for the parts of a program that name one.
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

/// Mark each rule condition and filter that refers to something that is no shape.
///
/// A shape is, by section 2.1 of SHACL, an instance of `sh:NodeShape` or
/// `sh:PropertyShape`, or it has a target or a parameter, or another shape
/// refers to it. pySHACL overlooks shapes that have only a parameter.
pub(crate) fn mark_unknown_shapes(
    store: &(impl GraphRead + ?Sized),
    shapes: &mut [Shape],
    components: &[Component],
) -> Result<()> {
    let mut declared = shape_nodes(store, false, false)?;
    for kind in ["NodeShape", "PropertyShape"] {
        declared.extend(instances(store, &iri(SH, kind).into())?);
    }
    let mut unknown = Vec::with_capacity(shapes.len());
    for shape in &*shapes {
        let known =
            declared.contains(&shape.node) || has_parameter(store, &shape.node, components)?;
        unknown.push((!known).then(|| shape.node.clone()));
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

fn has_parameter(
    store: &(impl GraphRead + ?Sized),
    node: &Term,
    components: &[Component],
) -> Result<bool> {
    for name in PARAMETERS {
        if !values(store, node, name)?.is_empty() {
            return Ok(true);
        }
    }
    for parameter in components.iter().flat_map(|c| &c.parameters) {
        if !objects(store, node, &parameter.declaration.path)?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}
