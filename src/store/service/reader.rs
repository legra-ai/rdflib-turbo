//! Where the solutions that a service must fit come from.

use std::sync::Arc;

use oxigraph::model::{GraphName, Term, Variable};
use oxigraph::sparql::{PreparedSparqlQuery, QueryResults};
use oxigraph::store::StoreSnapshot;
use pyo3::prelude::*;
use spargebra::Query;

use super::answer::Answers;
use crate::Result;
use crate::conformance::Policy;
use crate::store::functions::{Functions, Registered};
use crate::store::operations::{Operation, Reply};
use crate::store::output::{Answer, query_output};
use crate::store::session::Session;

/// One state of the data for all queries of a statement.
pub(super) enum Reader {
    Snapshot(StoreSnapshot, Arc<Policy>),
    /// Nobody else changes the data of an open transaction.
    Transaction(Arc<Session>),
}

/// A query, with the answers that it needs, that does not have its functions yet.
#[derive(Clone)]
pub(in crate::store) struct Question {
    query: Query,
    scope: Scope,
    answers: Answers,
}

impl Question {
    pub(super) fn new(query: Query, scope: &Scope, answers: &Answers) -> Self {
        Self {
            query,
            scope: scope.clone(),
            answers: answers.clone(),
        }
    }

    pub(in crate::store) fn prepare(self, functions: Functions) -> PreparedSparqlQuery {
        self.scope.prepare(self.query, &self.answers, functions)
    }
}

impl Reader {
    /// The solutions of a query, each with a term for every variable.
    pub(super) fn rows(
        &self,
        py: Python<'_>,
        question: Question,
        functions: Option<Registered>,
    ) -> PyResult<Vec<Vec<Term>>> {
        match self {
            Self::Snapshot(snapshot, _) => Registered::run(functions, py, |functions| {
                rows(
                    question
                        .prepare(functions)
                        .on_snapshot(snapshot)
                        .execute()?,
                )
            }),
            Self::Transaction(session) => {
                let reply = Registered::run_in(functions, py, session, |functions| {
                    Operation::ServiceRows(question, functions)
                })?;
                match reply {
                    Reply::Rows(rows) => Ok(rows),
                    _ => unreachable!("service rows reply type"),
                }
            }
        }
    }

    /// The results of a query for Python.
    pub(super) fn output(
        &self,
        py: Python<'_>,
        question: Question,
        graph_kind: &'static str,
        functions: Option<Registered>,
    ) -> PyResult<Answer> {
        let (kind, output, policy) = match self {
            Self::Snapshot(snapshot, policy) => {
                let (kind, output) = Registered::run(functions, py, |functions| {
                    let query = question.prepare(functions);
                    query_output(query.on_snapshot(snapshot).execute()?, graph_kind)
                })?;
                (kind, output, Arc::clone(policy))
            }
            Self::Transaction(session) => {
                let reply = Registered::run_in(functions, py, session, |functions| {
                    Operation::ServiceQuery(question, graph_kind, functions)
                })?;
                match reply {
                    Reply::Query(kind, output) => (kind, output, session.policy()),
                    _ => unreachable!("service query reply type"),
                }
            }
        };
        Ok((kind, output.into_python(policy)))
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
    fn prepare(
        &self,
        query: Query,
        answers: &Answers,
        functions: Functions,
    ) -> PreparedSparqlQuery {
        let mut query = functions
            .evaluator()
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
