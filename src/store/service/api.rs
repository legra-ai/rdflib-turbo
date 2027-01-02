//! `SERVICE` for the Python caller, which sends the requests.

use std::sync::{Arc, Mutex};

use pyo3::prelude::*;

use super::reader::{Reader, Scope};
use super::round::Round;
use super::statement::Statement;
use crate::store::functions::Registered;
use crate::store::native_store::NativeStore;
use crate::store::operations::{Operation, Reply, invalid};
use crate::store::output::Answer;
use crate::store::session::lock;
use crate::store::transaction::NativeTransaction;
use crate::store::{bindings, pattern};
use crate::{Result, error};

/// A query or update with at least one `SERVICE`.
///
/// For each service: `next`, then every `request` with its `answer`, then `finish`, or
/// `fail` for one with `SILENT`. After the last service the statement can run.
#[pyclass(frozen, module = "rdflib_turbo._native")]
pub(crate) struct NativeServices(Mutex<State>);

struct State {
    statement: Statement,
    reader: Reader,
    round: Option<Round>,
}

/// The text of a statement and what it is evaluated with.
struct Source {
    text: String,
    bindings: Option<String>,
    graph: Option<String>,
    union: bool,
    update: bool,
}

/// The initial bindings, the default graph, and whether that is the union of all graphs.
type ScopeInput = (Option<String>, Option<String>, bool);

impl Source {
    fn new(text: String, (bindings, graph, union): ScopeInput, update: bool) -> Self {
        Self {
            text,
            bindings,
            graph,
            union,
            update,
        }
    }

    fn open(self, reader: impl FnOnce() -> Result<Reader>) -> Result<Option<NativeServices>> {
        let scope = Scope {
            union: self.union,
            graph: self.graph.as_deref().map(pattern::graph).transpose()?,
            bindings: self.bindings.as_deref().map(bindings::decode).transpose()?,
        };
        let statement = if self.update {
            Statement::update(&self.text, scope)
        } else {
            Statement::query(&self.text, scope)
        }?;
        statement
            .map(|statement| {
                Ok(NativeServices(Mutex::new(State {
                    statement,
                    reader: reader()?,
                    round: None,
                })))
            })
            .transpose()
    }
}

impl State {
    /// The address of the next service, whether it is silent, and how many requests it needs.
    fn next(
        &mut self,
        py: Python<'_>,
        functions: Option<Registered>,
    ) -> PyResult<Option<(String, bool, usize)>> {
        let Some((site, question)) = self.statement.next().map_err(error)? else {
            return Ok(None);
        };
        let address = self.statement.endpoint(&site.id).map_err(error)?.to_owned();
        let asked = question
            .map(|question| {
                let rows = self.reader.rows(py, question.clone(), functions)?;
                PyResult::Ok((question, rows))
            })
            .transpose()?;
        let round = self.statement.round(site, asked).map_err(error)?;
        let result = (address, round.silent(), round.requests());
        self.round = Some(round);
        Ok(Some(result))
    }

    fn round(&mut self) -> Result<&mut Round> {
        self.round
            .as_mut()
            .ok_or_else(|| invalid("No SERVICE is open"))
    }

    fn close(&mut self, failed: bool) -> Result<()> {
        let round = self
            .round
            .take()
            .ok_or_else(|| invalid("No SERVICE is open"))?;
        let (id, table) = round.into_table();
        self.statement
            .resolve(id, if failed { table.failed() } else { table });
        Ok(())
    }
}

impl NativeServices {
    fn with<T: Send>(
        &self,
        py: Python<'_>,
        call: impl FnOnce(&mut State) -> Result<T> + Send,
    ) -> PyResult<T> {
        py.detach(|| call(&mut *lock(&self.0)?)).map_err(error)
    }

    /// The same for a call that evaluates, and so may need registered functions.
    ///
    /// The lock is taken without the GIL. A function gets the GIL while the lock is held, and
    /// no thread waits for the lock with the GIL.
    fn evaluate<T: Send>(
        &self,
        py: Python<'_>,
        call: impl FnOnce(Python<'_>, &mut State) -> PyResult<T> + Send,
    ) -> PyResult<T> {
        py.detach(|| {
            let mut state = lock(&self.0).map_err(error)?;
            Python::attach(|py| call(py, &mut state))
        })
    }
}

#[pymethods]
impl NativeServices {
    /// Prepare a statement for its services, or give `None` if it has none.
    ///
    /// Its queries all see the store as it is now.
    #[staticmethod]
    fn on_store(
        py: Python<'_>,
        store: &NativeStore,
        text: String,
        scope: ScopeInput,
        update: bool,
    ) -> PyResult<Option<Self>> {
        let source = Source::new(text, scope, update);
        py.detach(|| {
            source.open(|| {
                Ok(Reader::Snapshot(
                    store.snapshot()?.snapshot(),
                    store.policy()?,
                ))
            })
        })
        .map_err(error)
    }

    /// The same inside an open transaction.
    #[staticmethod]
    fn on_transaction(
        py: Python<'_>,
        transaction: &NativeTransaction,
        text: String,
        scope: ScopeInput,
        update: bool,
    ) -> PyResult<Option<Self>> {
        let source = Source::new(text, scope, update);
        py.detach(|| source.open(|| Ok(Reader::Transaction(Arc::clone(&transaction.session)))))
            .map_err(error)
    }

    #[pyo3(signature = (functions=None))]
    fn next(
        &self,
        py: Python<'_>,
        functions: Option<Registered>,
    ) -> PyResult<Option<(String, bool, usize)>> {
        self.evaluate(py, |py, state| state.next(py, functions))
    }

    fn request(&self, py: Python<'_>, request: usize) -> PyResult<String> {
        self.with(py, |state| state.round()?.query(request))
    }

    fn answer(&self, py: Python<'_>, request: usize, answer: &[u8]) -> PyResult<()> {
        self.with(py, |state| state.round()?.answer(request, answer))
    }

    fn finish(&self, py: Python<'_>) -> PyResult<()> {
        self.with(py, |state| state.close(false))
    }

    fn fail(&self, py: Python<'_>) -> PyResult<()> {
        self.with(py, |state| state.close(true))
    }

    /// The endpoint, the place and text of the pattern, and the solutions of each service,
    /// for an evaluation in Python.
    fn tables(&self, py: Python<'_>) -> PyResult<Vec<(String, usize, String, String)>> {
        self.with(py, |state| state.statement.tables())
    }

    /// The kind and output of a query's result.
    #[pyo3(signature = (functions=None))]
    fn query(&self, py: Python<'_>, functions: Option<Registered>) -> PyResult<Answer> {
        self.evaluate(py, |py, state| {
            let (question, kind) = state.statement.answered_query().map_err(error)?;
            state.reader.output(py, question, kind, functions)
        })
    }

    /// Whether the services of an update got every value that they would get now.
    #[pyo3(signature = (transaction, functions=None))]
    fn is_current(
        &self,
        py: Python<'_>,
        transaction: &NativeTransaction,
        functions: Option<Registered>,
    ) -> PyResult<bool> {
        self.evaluate(py, |py, state| {
            let update = Box::new(state.statement.answered_update().map_err(error)?);
            let reply = Registered::run_in(functions, py, &transaction.session, |functions| {
                Operation::ServicesAreCurrent(update, functions)
            })?;
            match reply {
                Reply::Bool(current) => Ok(current),
                _ => unreachable!("service check reply type"),
            }
        })
    }

    /// Run the operations from `start` up to `stop` of an update with its answers.
    #[pyo3(signature = (transaction, start, stop, functions=None))]
    fn update(
        &self,
        py: Python<'_>,
        transaction: &NativeTransaction,
        start: usize,
        stop: usize,
        functions: Option<Registered>,
    ) -> PyResult<()> {
        self.evaluate(py, |py, state| {
            let update = Box::new(state.statement.answered_update().map_err(error)?);
            Registered::run_in(functions, py, &transaction.session, |functions| {
                Operation::ServiceUpdate(update, start..stop, functions)
            })
            .map(|_| ())
        })
    }
}
