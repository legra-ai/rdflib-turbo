//! SPARQL Update, as a whole or in parts with a `LOAD` between them.
use std::ops::Range;

use oxigraph::sparql::{PreparedSparqlUpdate, SparqlEvaluator};
use oxigraph::store::Transaction;
use pyo3::prelude::*;
use spargebra::GraphUpdateOperation;
use spargebra::term::GraphName;

use super::operations::{invalid, runtime};
use super::pattern;
use super::service::refuse_operations;
use crate::{Result, error};

/// Where an update reads and writes without GRAPH, WITH or USING.
pub(super) enum UpdateScope {
    Default,
    Graph(oxigraph::model::GraphName),
    /// It writes to the default graph, but a WHERE searches all graphs.
    Union,
}

impl UpdateScope {
    pub(super) fn new(graph: Option<&str>, union: bool) -> Result<Self> {
        match graph {
            Some(graph) => pattern::graph(graph).map(Self::Graph),
            None if union => Ok(Self::Union),
            None => Ok(Self::Default),
        }
    }

    fn apply(self, update: PreparedSparqlUpdate) -> PreparedSparqlUpdate {
        match self {
            Self::Default => update,
            Self::Graph(graph) => update.with_default_graph(graph),
            Self::Union => update.with_default_graph_as_union(),
        }
    }
}

/// The operations in a range of one update request.
pub(super) struct Part {
    pub source: String,
    pub graph: Option<String>,
    pub union: bool,
    pub bindings: Option<String>,
    pub range: Range<usize>,
}

impl Part {
    pub(super) fn execute(self, transaction: &mut Transaction<'_>) -> Result<()> {
        let scope = UpdateScope::new(self.graph.as_deref(), self.union)?;
        let update = prepare_update(&self.source, self.bindings, scope)?;
        if self.range.start > self.range.end || self.range.end > update.operations().len() {
            return Err(invalid("No such operations in the update"));
        }
        update
            .select_operations(self.range)
            .on_transaction(transaction)
            .execute()
            .map_err(runtime)
    }
}

pub(super) fn execute_update(
    transaction: &mut Transaction<'_>,
    source: String,
    bindings: Option<String>,
    scope: UpdateScope,
) -> Result<()> {
    prepare_update(&source, bindings, scope)?
        .on_transaction(transaction)
        .execute()
        .map_err(runtime)
}

fn parse_update(source: &str, in_context: bool) -> Result<PreparedSparqlUpdate> {
    let evaluator = if in_context {
        SparqlEvaluator::new().with_rdflib_query_context()
    } else {
        SparqlEvaluator::new()
    };
    evaluator.parse_update(source).map_err(invalid)
}

fn prepare_update(
    source: &str,
    bindings: Option<String>,
    scope: UpdateScope,
) -> Result<PreparedSparqlUpdate> {
    let mut update = parse_update(source, bindings.is_some())?;
    refuse_operations(update.operations())?;
    if let Some(bindings) = bindings {
        update = update.with_initial_bindings(super::bindings::decode(&bindings)?);
    }
    Ok(scope.apply(update))
}

/// One `LOAD`: its place among the operations, address, `SILENT` and destination.
type Load = (usize, String, bool, Option<String>);

/// The number of operations in an update request, and its `LOAD`s.
#[pyfunction]
pub(super) fn update_loads(
    py: Python<'_>,
    source: &str,
    in_context: bool,
) -> PyResult<(usize, Vec<Load>)> {
    py.detach(|| {
        let update = parse_update(source, in_context)?;
        let loads = update
            .operations()
            .iter()
            .enumerate()
            .filter_map(|(index, operation)| match operation {
                GraphUpdateOperation::Load {
                    silent,
                    source,
                    destination,
                } => Some((
                    index,
                    source.as_str().to_owned(),
                    *silent,
                    match destination {
                        GraphName::NamedNode(graph) => Some(graph.as_str().to_owned()),
                        GraphName::DefaultGraph => None,
                    },
                )),
                _ => None,
            })
            .collect();
        Ok((update.operations().len(), loads))
    })
    .map_err(error)
}
