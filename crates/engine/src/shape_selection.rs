//! Shape references of one program, optionally limited to selected shapes.
//!
//! pySHACL's `use_shapes` loads the selected shapes and the blank-node shapes
//! they contain. A constraint that references any other named shape skips that
//! reference; shapes outside the selection are never read.

use std::collections::{HashMap, HashSet};

use oxigraph::model::*;

use crate::declaration::{DeclarationKind, DeclaredIn};
use crate::graph::*;
use crate::path::rdf_list;
use crate::{Error, GraphRead, Result};

/// The shape-expecting parameters whose blank-node values belong to a shape.
const SHAPES: [&str; 5] = [
    "property",
    "node",
    "not",
    "qualifiedValueShape",
    "memberShape",
];
/// The shape-expecting parameters that take a list of shapes.
const SHAPE_LISTS: [&str; 3] = ["and", "or", "xone"];

/// The selected shapes and the blank-node shapes they contain.
pub(crate) fn discover(
    store: &(impl GraphRead + ?Sized),
    selected: &[Term],
    advanced: bool,
) -> Result<HashSet<Term>> {
    for shape in selected {
        let described = store
            .matching_quads(
                Some(shape.as_ref()),
                None,
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .next()
            .transpose()?
            .is_some();
        if !described {
            return Err(Error::ShapeLoad {
                message: "Shape listed in use_shapes does not exist in the SHACL ShapesGraph.",
                link: "https://www.w3.org/TR/shacl/#shapes-graph",
            });
        }
    }
    let mut nodes = selected.iter().cloned().collect();
    add_contained(store, &mut nodes)?;
    if advanced {
        // A rule condition or expression filter has no meaning without its
        // shape, so that shape is compiled whether or not it is selected.
        for shape in nodes.clone() {
            for rule in values(store, &shape, "rule")? {
                for condition in values(store, &rule, "condition")? {
                    if condition == Term::from(iri(RDF, "nil"))
                        || !objects(store, &condition, &iri(RDF, "first"))?.is_empty()
                    {
                        nodes.extend(
                            rdf_list(store, &condition).declared_in(DeclarationKind::Rule)?,
                        );
                    } else {
                        nodes.insert(condition);
                    }
                }
            }
        }
        for owner in subjects(store, &iri(SH, "filterShape"), None)? {
            nodes.extend(values(store, &owner, "filterShape")?);
        }
        add_contained(store, &mut nodes)?;
    }
    Ok(nodes)
}

/// Add every blank-node shape reachable from `nodes` through blank nodes.
pub(crate) fn add_contained(
    store: &(impl GraphRead + ?Sized),
    nodes: &mut HashSet<Term>,
) -> Result<()> {
    let mut pending: Vec<_> = nodes.iter().cloned().collect();
    while let Some(node) = pending.pop() {
        let mut references = Vec::new();
        for name in SHAPES {
            references.extend(values(store, &node, name)?);
        }
        for name in SHAPE_LISTS {
            for list in values(store, &node, name)? {
                references.extend(rdf_list(store, &list).declared_in(DeclarationKind::Shape)?);
            }
        }
        for shape in references {
            if matches!(shape, Term::BlankNode(_)) && nodes.insert(shape.clone()) {
                pending.push(shape);
            }
        }
    }
    Ok(())
}

/// Compiled shape indexes by node, with the selection that limits references.
pub(crate) struct ShapeReferences<'a> {
    indices: HashMap<Term, usize>,
    selected: &'a [Term],
}

impl<'a> ShapeReferences<'a> {
    /// `selected` is empty when every shape of the graph is in use.
    pub fn new(nodes: &[Term], selected: &'a [Term]) -> Self {
        Self {
            indices: nodes.iter().cloned().zip(0..).collect(),
            selected,
        }
    }

    /// Every compiled shape, including those only a rule or expression uses.
    pub fn indices(&self) -> &HashMap<Term, usize> {
        &self.indices
    }

    /// Whether a constraint skips its reference to `shape`.
    pub fn skips(&self, shape: &Term) -> bool {
        !self.selected.is_empty()
            && if matches!(shape, Term::BlankNode(_)) {
                // A blank-node shape inside an unselected shape was not loaded.
                !self.indices.contains_key(shape)
            } else {
                !self.selected.contains(shape)
            }
    }

    /// The referenced shape, or `None` when the selection leaves it out.
    pub fn resolve(&self, shape: &Term) -> Result<Option<usize>> {
        if self.skips(shape) {
            return Ok(None);
        }
        self.indices
            .get(shape)
            .copied()
            .map(Some)
            .ok_or_else(|| Error::Invalid(format!("Unknown shape {shape}")))
    }
}
