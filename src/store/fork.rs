//! Independent native ownership for explicitly requested scoped graph copies.

use std::sync::{Arc, Mutex};

use oxigraph::model::GraphName;
use oxigraph::store::{Store, Transaction};
use pyshacl_turbo_engine::GraphRead;

use super::NativeStore;
use super::operations::{Reply, runtime};
use super::pattern;
use super::session::Control;
use crate::Result;

impl NativeStore {
    #[cfg(test)]
    pub(super) fn from_store(store: Store) -> Self {
        Self::from_store_with_policy(store, Arc::default())
    }

    pub(super) fn from_store_with_policy(
        store: Store,
        policy: Arc<crate::conformance::Policy>,
    ) -> Self {
        Self {
            control: Arc::new(Mutex::new(Control::with_policy(store, policy))),
        }
    }

    pub(super) fn open_with_policy(
        path: Option<String>,
        read_only: bool,
        policy: Arc<crate::conformance::Policy>,
    ) -> Result<Self> {
        let store = match path {
            None => Store::new().map_err(runtime)?,
            Some(path) => {
                #[cfg(feature = "persistence")]
                {
                    if read_only {
                        Store::open_read_only(path)
                    } else {
                        Store::open(path)
                    }
                    .map_err(runtime)?
                }
                #[cfg(not(feature = "persistence"))]
                {
                    let _ = (path, read_only);
                    return Err(crate::Error::Unsupported(
                        "This build has no RocksDB persistence support".into(),
                    ));
                }
            }
        };
        Ok(Self::from_store_with_policy(store, policy))
    }

    pub(super) fn from_copy_reply(reply: Reply, policy: Arc<crate::conformance::Policy>) -> Self {
        match reply {
            Reply::Store(store) => Self::from_store_with_policy(store, policy),
            _ => unreachable!("native fork reply type"),
        }
    }
}

/// Where a copied graph's statements are placed in the independent owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Placement {
    /// Every statement keeps its physical graph name.
    Retained,
    /// Statements become default-graph statements; the selected name is dropped.
    DefaultGraph,
}

impl Placement {
    pub(super) const fn from_flag(into_default: bool) -> Self {
        if into_default {
            Self::DefaultGraph
        } else {
            Self::Retained
        }
    }
}

pub(super) fn fork(
    source: &Transaction<'_>,
    graph: Option<String>,
    placement: Placement,
) -> Result<Store> {
    let graph = graph.as_deref().map(pattern::graph).transpose()?;
    copy_graph(source, graph, placement)
}

pub(super) fn copy_graph(
    source: &(impl GraphRead + ?Sized),
    graph: Option<GraphName>,
    placement: Placement,
) -> Result<Store> {
    let copied = Store::new().map_err(runtime)?;
    let mut output = copied.start_transaction().map_err(runtime)?;
    for quad in source.matching_quads(None, None, None, graph.as_ref().map(GraphName::as_ref)) {
        let mut quad = quad?;
        if placement == Placement::DefaultGraph {
            quad.graph_name = GraphName::DefaultGraph;
        }
        output.insert_generalized(&quad);
    }
    if placement == Placement::DefaultGraph {
        output.commit().map_err(runtime)?;
        return Ok(copied);
    }
    match graph {
        None => {
            for graph in source.named_graphs() {
                output.insert_named_graph(&graph?);
            }
        }
        Some(GraphName::NamedNode(graph)) => {
            if source.contains_named_graph(&graph.clone().into())? {
                output.insert_named_graph(&graph);
            }
        }
        Some(GraphName::BlankNode(graph)) => {
            if source.contains_named_graph(&graph.clone().into())? {
                output.insert_named_graph(&graph);
            }
        }
        Some(GraphName::DefaultGraph) => {}
    }
    output.commit().map_err(runtime)?;
    Ok(copied)
}

#[cfg(test)]
#[path = "fork_tests.rs"]
mod tests;
