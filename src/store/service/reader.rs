//! Where the solutions that a service must fit come from.

use std::sync::Arc;

use oxigraph::model::{GraphName, Term, Variable};
use oxigraph::sparql::{PreparedSparqlQuery, QueryResults, SparqlEvaluator};
use oxigraph::store::StoreSnapshot;
use spargebra::Query;

use super::answer::Answers;
use crate::Result;
use crate::store::operations::{Operation, Reply};
use crate::store::output::query_output;
use crate::store::session::Session;

/// One state of the data for all queries of a statement.
pub(super) enum Reader {
    Snapshot(StoreSnapshot),
    /// Nobody else changes the data of an open transaction.
    Transaction(Arc<Session>),
}

impl Reader {
    /// The solutions of a query, each with a term for every variable.
    pub(super) fn rows(&self, query: PreparedSparqlQuery) -> Result<Vec<Vec<Term>>> {
        match self {
            Self::Snapshot(snapshot) => rows(query.on_snapshot(snapshot).execute()?),
            Self::Transaction(session) => match session.execute(Operation::ServiceRows(query))? {
                Reply::Rows(rows) => Ok(rows),
                _ => unreachable!("service rows reply type"),
            },
        }
    }

    /// The results of a query for Python.
    pub(super) fn output(
        &self,
        query: PreparedSparqlQuery,
        graph_kind: &'static str,
    ) -> Result<(String, String)> {
        match self {
            Self::Snapshot(snapshot) => {
                query_output(query.on_snapshot(snapshot).execute()?, graph_kind)
            }
            Self::Transaction(session) => {
                match session.execute(Operation::ServiceQuery(query, graph_kind))? {
                    Reply::Query(kind, text) => Ok((kind, text)),
                    _ => unreachable!("service query reply type"),
                }
            }
        }
    }
}

/// The solutions of a `SELECT` that binds each of its variables.
pub(in crate::store) fn rows(results: QueryResults<'_>) -> Result<Vec<Vec<Term>>> {
    let QueryResults::Solutions(solutions) = results else {
        unreachable!("the rows for a service are selected");
    };
    solutions
        .map(|solution| Ok(solution?.values().iter().flatten().cloned().collect()))
        .collect()
}

/// What a query sees beside its own text.
#[derive(Clone, Default)]
pub(super) struct Scope {
    /// The default graph is the union of all graphs.
    pub union: bool,
    /// The default graph, if it is another one.
    pub graph: Option<GraphName>,
    /// Terms from the caller, or `None` for the standard evaluation.
    pub bindings: Option<Vec<(Variable, Term)>>,
}

impl Scope {
    pub(super) fn prepare(&self, query: Query, answers: &Answers) -> PreparedSparqlQuery {
        let mut query = SparqlEvaluator::new()
            .with_default_service_handler(answers.clone())
            .for_query(query);
        if query.dataset().is_default_dataset() {
            if self.union {
                query.dataset_mut().set_default_graph_as_union();
            } else if let Some(graph) = &self.graph {
                query.dataset_mut().set_default_graph(vec![graph.clone()]);
            }
        }
        match &self.bindings {
            Some(bindings) => query.with_initial_bindings(bindings.clone()),
            None => query,
        }
    }
}
