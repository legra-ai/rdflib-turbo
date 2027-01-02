//! SPARQL Update, as a whole or in parts with a `LOAD` between them.
use std::ops::Range;

use oxigraph::sparql::PreparedSparqlUpdate;
use oxigraph::store::Transaction;
use spargebra::GraphUpdateOperation;
use spargebra::term::GraphName;

use super::functions::Functions;
use super::operations::{Reply, invalid, runtime};
use super::pattern;
use super::service::operation_asks;
use crate::{Error, Result};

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
    pub(super) fn execute(
        self,
        transaction: &mut Transaction<'_>,
        functions: Functions,
    ) -> Result<()> {
        let scope = UpdateScope::new(self.graph.as_deref(), self.union)?;
        let update = prepare_update(&self.source, self.bindings, scope, functions)?;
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

/// One `LOAD`: its place among the operations, address, `SILENT` and destination.
type Load = (usize, String, bool, Option<String>);

/// What an update needs from elsewhere before it can run: the number of its operations, its
/// `LOAD`s, and whether it has `SERVICE`.
pub(super) type Needs = (usize, Vec<Load>, bool);

fn needs(operations: &[GraphUpdateOperation]) -> Option<Needs> {
    let loads = operations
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
        .collect::<Vec<_>>();
    let asks = operations.iter().any(operation_asks);
    (asks || !loads.is_empty()).then_some((operations.len(), loads, asks))
}

/// Run an update, or change nothing and tell what it needs from elsewhere.
///
/// A graph gives its bindings, and can get what the update needs. Other callers cannot.
pub(super) fn execute_update(
    transaction: &mut Transaction<'_>,
    source: String,
    bindings: Option<String>,
    scope: UpdateScope,
    functions: Functions,
) -> Result<Reply> {
    let of_graph = bindings.is_some();
    let update = prepare_update(&source, bindings, scope, functions)?;
    match needs(update.operations()) {
        Some(needs) if of_graph => return Ok(Reply::Needs(needs)),
        Some((_, loads, _)) => {
            let keyword = if loads.is_empty() { "SERVICE" } else { "LOAD" };
            return Err(Error::Unsupported(format!(
                "{keyword} outside the queries and updates of Graph and Dataset"
            )));
        }
        None => {}
    }
    update
        .on_transaction(transaction)
        .execute()
        .map_err(runtime)?;
    Ok(Reply::Done)
}

fn prepare_update(
    source: &str,
    bindings: Option<String>,
    scope: UpdateScope,
    functions: Functions,
) -> Result<PreparedSparqlUpdate> {
    let mut evaluator = functions.evaluator();
    if bindings.is_some() {
        evaluator = evaluator.with_rdflib_query_context();
    }
    let mut update = evaluator.parse_update(source).map_err(invalid)?;
    if let Some(bindings) = bindings {
        update = update.with_initial_bindings(super::bindings::decode(&bindings)?);
    }
    Ok(scope.apply(update))
}
