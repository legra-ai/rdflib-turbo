//! Functions that a program registers with RDFLib, called from one native statement.
//!
//! The evaluation runs without the GIL and takes it for a call only. A call always runs on the
//! thread that asked for the statement, as in RDFLib: a transaction has its own native thread,
//! which passes its calls back and waits for the answer.

use std::sync::{Arc, Mutex};

use oxigraph::model::{NamedNode, Term};
use oxigraph::sparql::{CancellationToken, SparqlEvaluator};
use pyo3::prelude::*;
use pyshacl_turbo_engine::FunctionHost;
use shacl_bindings::{PythonCalls, ShapeFunctions};
use spargebra::SparqlParser;

use super::channel::{Ended, Sender, channel};
use super::operations::{Operation, Reply};
use super::output::OwnedTermOutput;
use super::session::Session;
use super::typed::{self, TermTuple};
use crate::rdf12::JsonTerm;
use crate::{Error, Result, error};

/// What Python hands over: the registered names, the casts that are taken away, and the call.
#[derive(FromPyObject)]
pub(super) struct Registered(Vec<String>, Vec<String>, Py<PyAny>);

/// A term for Python: kind, value, datatype, language and direction. A triple term is JSON.
type Argument = (
    &'static str,
    String,
    Option<String>,
    Option<String>,
    Option<&'static str>,
);

/// An exception was kept for the caller, and the evaluation has to stop.
pub(super) struct Stopped;

pub(super) type Answer = std::result::Result<Option<Term>, Stopped>;

/// A call that another thread makes for the evaluation.
pub(super) struct Request {
    name: NamedNode,
    arguments: Vec<Term>,
    answer: Sender<Answer>,
}

impl Request {
    /// Make the call. The evaluation stops waiting only if its thread has failed.
    pub(super) fn answer_with(self, call: impl FnOnce(&NamedNode, &[Term]) -> Answer) {
        let _ = self.answer.send(call(&self.name, &self.arguments));
    }
}

/// The Python side of the calls, with the exception that ended the evaluation.
pub(super) struct Callee {
    call: Py<PyAny>,
    failure: Mutex<Option<PyErr>>,
}

impl Callee {
    fn new(call: Py<PyAny>) -> Arc<Self> {
        Arc::new(Self {
            call,
            failure: Mutex::new(None),
        })
    }

    fn call(&self, name: &NamedNode, arguments: &[Term]) -> Answer {
        Python::attach(|py| self.answer(py, name, arguments)).map_err(|raised| {
            if let Ok(mut failure) = self.failure.lock() {
                failure.get_or_insert(raised);
            }
            Stopped
        })
    }

    fn answer(
        &self,
        py: Python<'_>,
        name: &NamedNode,
        arguments: &[Term],
    ) -> PyResult<Option<Term>> {
        let arguments = arguments
            .iter()
            .map(argument)
            .collect::<PyResult<Vec<_>>>()?;
        self.call
            .bind(py)
            .call1((name.as_str(), arguments))?
            .extract::<Option<TermTuple>>()?
            .map(|term| typed::term(term).map_err(error))
            .transpose()
    }

    /// The result of the statement, or the exception that a function raised in it.
    fn finish<T>(&self, result: Result<T>) -> PyResult<T> {
        self.raised().map_or_else(|| result.map_err(error), Err)
    }
}

/// The functions that a query or an update calls by their IRI. Its own evaluation reports a
/// text with an error.
#[pyfunction]
pub(super) fn called_functions(py: Python<'_>, source: &str) -> Vec<String> {
    py.detach(|| {
        // bounded: the calls in the text of one statement.
        let mut names = Vec::new();
        let mut keep = |name: &NamedNode| names.push(name.as_str().to_owned());
        let parser = SparqlParser::new().with_rdflib_query_context();
        if let Ok(query) = parser.clone().parse_query(source) {
            query.visit_called_functions(&mut keep);
        } else if let Ok(update) = parser.parse_update(source) {
            update.visit_called_functions(&mut keep);
        }
        names
    })
}

fn argument(term: &Term) -> PyResult<Argument> {
    Ok(match JsonTerm::from(term) {
        JsonTerm::Uri { value } => ("uri", value.to_owned(), None, None, None),
        JsonTerm::Blank { value } => ("bnode", value.to_owned(), None, None, None),
        JsonTerm::Literal {
            value,
            datatype,
            language,
            direction,
        } => (
            "literal",
            value.to_owned(),
            datatype.map(str::to_owned),
            language.map(str::to_owned),
            direction,
        ),
        JsonTerm::Triple { .. } => {
            let text = serde_json::to_string(&OwnedTermOutput::from(term))
                .map_err(|failed| error(Error::Runtime(failed.to_string())))?;
            ("triple", text, None, None, None)
        }
    })
}

#[derive(Clone)]
pub(super) enum Route {
    Here(Arc<Callee>),
    Caller(Arc<Sender<Request>>),
}

impl Route {
    fn call(&self, name: &NamedNode, arguments: &[Term]) -> Answer {
        match self {
            Self::Here(callee) => callee.call(name, arguments),
            Self::Caller(requests) => {
                // bounded: one call at a time, for which the evaluation waits.
                let (answer, answered) = channel();
                requests
                    .send(Request {
                        name: name.clone(),
                        arguments: arguments.to_vec(),
                        answer,
                    })
                    .map_err(|Ended| Stopped)?;
                answered.recv().map_err(|Ended| Stopped)?
            }
        }
    }
}

/// In shapes, a call that stops the evaluation is the engine's error for an extension.
impl FunctionHost for Route {
    fn call(
        &self,
        name: &NamedNode,
        arguments: &[Term],
    ) -> pyshacl_turbo_engine::Result<Option<Term>> {
        Self::call(self, name, arguments).map_err(|Stopped| pyshacl_turbo_engine::Error::Extension)
    }
}

impl FunctionHost for Callee {
    fn call(
        &self,
        name: &NamedNode,
        arguments: &[Term],
    ) -> pyshacl_turbo_engine::Result<Option<Term>> {
        Self::call(self, name, arguments).map_err(|Stopped| pyshacl_turbo_engine::Error::Extension)
    }
}

impl PythonCalls for Callee {
    fn raised(&self) -> Option<PyErr> {
        self.failure.lock().ok().and_then(|mut kept| kept.take())
    }
}

/// Functions for the SPARQL of shapes. `call` answers as for a statement.
#[pyfunction]
pub(super) fn shape_functions(names: Vec<String>, call: Py<PyAny>) -> ShapeFunctions {
    let names = names.into_iter().map(NamedNode::new_unchecked).collect();
    ShapeFunctions::new(names, Callee::new(call))
}

#[derive(Clone)]
struct Calls {
    names: Vec<String>,
    absent: Vec<String>,
    route: Route,
    /// Set when a function has raised: the evaluation then ends as soon as it can.
    stop: CancellationToken,
}

/// The registered functions of one statement. Most statements have none.
#[derive(Clone, Default)]
pub(super) struct Functions(Option<Calls>);

impl Functions {
    /// Whether a function raised, asked after the statement has run.
    pub(super) fn stop_signal(&self) -> Option<CancellationToken> {
        self.0.as_ref().map(|calls| calls.stop.clone())
    }

    /// An evaluator that calls these functions before its own casts.
    pub(super) fn evaluator(self) -> SparqlEvaluator {
        let evaluator = SparqlEvaluator::new();
        let Some(calls) = self.0 else {
            return evaluator;
        };
        let stop = calls.stop;
        let evaluator = calls.absent.into_iter().fold(evaluator, |evaluator, name| {
            evaluator.with_custom_function(NamedNode::new_unchecked(name), |_| None)
        });
        calls
            .names
            .into_iter()
            .fold(evaluator, |evaluator, name| {
                let name = NamedNode::new_unchecked(name);
                let route = calls.route.clone();
                let stop = stop.clone();
                evaluator.with_custom_function(name.clone(), move |arguments| {
                    if stop.is_cancelled() {
                        return None;
                    }
                    route.call(&name, arguments).unwrap_or_else(|Stopped| {
                        stop.cancel();
                        None
                    })
                })
            })
            .with_cancellation_token(stop)
    }
}

impl Registered {
    fn with(self, route: impl FnOnce(Py<PyAny>) -> Route) -> Functions {
        let Self(names, absent, call) = self;
        Functions(Some(Calls {
            names,
            absent,
            route: route(call),
            stop: CancellationToken::new(),
        }))
    }

    /// Run a statement on the thread of the caller, without the GIL between calls.
    pub(super) fn run<T: Send>(
        registered: Option<Self>,
        py: Python<'_>,
        statement: impl FnOnce(Functions) -> Result<T> + Send,
    ) -> PyResult<T> {
        let Some(registered) = registered else {
            return py.detach(|| statement(Functions::default())).map_err(error);
        };
        let callee = Callee::new(registered.2.clone_ref(py));
        let functions = registered.with(|_| Route::Here(Arc::clone(&callee)));
        callee.finish(py.detach(|| statement(functions)))
    }

    /// Run an operation on the thread of its transaction, and its calls on this one.
    pub(super) fn run_in(
        registered: Option<Self>,
        py: Python<'_>,
        session: &Session,
        operation: impl FnOnce(Functions) -> Operation + Send,
    ) -> PyResult<Reply> {
        let Some(registered) = registered else {
            return py
                .detach(|| session.execute(operation(Functions::default())))
                .map_err(error);
        };
        let callee = Callee::new(registered.2.clone_ref(py));
        // bounded: the transaction waits for each answer.
        let (sender, requests) = channel();
        let operation = operation(registered.with(|_| Route::Caller(Arc::new(sender))));
        callee.finish(py.detach(|| {
            session.execute_with_calls(operation, requests, |request| {
                request.answer_with(|name, arguments| callee.call(name, arguments));
            })
        }))
    }
}
