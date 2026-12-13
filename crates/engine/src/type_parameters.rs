//! Compile the distinct single and list forms of Core type parameters.

use oxigraph::model::{NamedNode, Term};

use crate::model::{NamedOrList, NodeKind, NodeKindParameter};
use crate::path::rdf_list;
use crate::structural::named_role;
use crate::{Error, GraphRead, Result};

pub(super) fn named_values(
    graph: &(impl GraphRead + ?Sized),
    value: Term,
    role: &str,
) -> Result<NamedOrList<NamedNode>> {
    if matches!(value, Term::BlankNode(_)) {
        Ok(NamedOrList::List(
            rdf_list(graph, &value)?
                .into_iter()
                .map(|member| named_role(member, role))
                .collect::<Result<_>>()?,
        ))
    } else {
        Ok(NamedOrList::One(named_role(value, role)?))
    }
}

pub(super) fn node_kinds(
    graph: &(impl GraphRead + ?Sized),
    value: Term,
) -> Result<NodeKindParameter> {
    let parse = |kind: NamedNode| {
        NodeKind::from_iri(kind.as_str())
            .map_err(|_| Error::Invalid(format!("Invalid sh:nodeKind {kind}")))
    };
    match named_values(graph, value, "sh:nodeKind")? {
        NamedOrList::One(kind) => Ok(NodeKindParameter::new(parse(kind)?)),
        NamedOrList::List(kinds) => {
            NodeKindParameter::try_list(kinds.into_iter().map(parse).collect::<Result<_>>()?)
                .map_err(|error| Error::Invalid(format!("Invalid sh:nodeKind list: {error}")))
        }
    }
}
