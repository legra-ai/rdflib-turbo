//! A Python object serving as the engine's extension host.
//!
//! The engine calls this host only for extensions registered in Python. Each
//! call attaches to the interpreter, passes terms as exact term records
//! `(kind, value, datatype, language)`, and keeps the first Python exception so the binding can raise it
//! unchanged once native validation returns.
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use pyo3::prelude::*;
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{
    Error, ExtensionGraph, ExtensionHost, ExtensionResult, Extensions, HostChanges, Result,
};

use crate::host_values;
use crate::terms::{self, Record};

/// The Python host and its state for one validation call.
pub struct PythonExtensions {
    host: Py<PyAny>,
    /// The data graph as last handed to Python; dropped when the engine changes the data.
    data: Mutex<Option<Py<PyAny>>>,
    error: Mutex<Option<PyErr>>,
    /// The ignored constraints that this call has warned of.
    ignored: Mutex<HashSet<(Term, NamedNode)>>,
    /// Whether rules gave facts about literals, which the data graph for Python misses.
    unseen: AtomicBool,
    /// Whether this call has warned of them.
    warned: AtomicBool,
}

/// One host result as Python returns it.
type PythonResult = (
    Record,
    Record,
    Option<Record>,
    Option<Record>,
    Option<Record>,
    Vec<Record>,
    String,
);

/// A statement as Python gives it.
type Statement = (Record, Record, Record);

impl PythonExtensions {
    /// Wrap an optional Python host; `None` keeps validation fully native.
    pub fn new(host: Option<Py<PyAny>>) -> Option<std::sync::Arc<Self>> {
        host.map(|host| {
            std::sync::Arc::new(Self {
                host,
                data: Mutex::new(None),
                error: Mutex::new(None),
                ignored: Mutex::new(HashSet::new()),
                unseen: AtomicBool::new(false),
                warned: AtomicBool::new(false),
            })
        })
    }

    /// The engine handle for these callbacks.
    pub fn handle(self: &std::sync::Arc<Self>) -> Extensions {
        Extensions(self.clone())
    }

    /// Replace a native extension failure by the Python exception that caused it.
    pub fn error(&self, error: Error) -> PyErr {
        if matches!(error, Error::Extension)
            && let Some(error) = self.error.lock().expect("extension error lock").take()
        {
            return error;
        }
        super::error(error)
    }

    /// Replace an already raised failure by the Python exception that caused it.
    pub fn python_error(&self, _py: Python<'_>, error: PyErr) -> PyErr {
        self.error
            .lock()
            .expect("extension error lock")
            .take()
            .unwrap_or(error)
    }

    fn call<T>(&self, operation: impl FnOnce(Python<'_>) -> PyResult<T>) -> Result<T> {
        Python::attach(|py| match operation(py) {
            Ok(value) => Ok(value),
            Err(error) => {
                let mut stored = self.error.lock().expect("extension error lock");
                if stored.is_none() {
                    *stored = Some(error);
                }
                Err(Error::Extension)
            }
        })
    }

    fn data(&self, py: Python<'_>, graph: &dyn ExtensionGraph) -> PyResult<Py<PyAny>> {
        // The host lives as long as one validation, so this warns once.
        if self.unseen.swap(false, Ordering::Relaxed) && !self.warned.swap(true, Ordering::Relaxed)
        {
            crate::shape_warnings::log_unseen_facts(py);
        }
        let mut cached = self.data.lock().expect("extension data lock");
        if let Some(data) = &*cached {
            return Ok(data.clone_ref(py));
        }
        let mut dataset = Dataset::new();
        graph
            .visit_quads(&mut |quad| {
                dataset.insert(&quad);
                Ok(())
            })
            .map_err(super::error)?;
        let converted = terms::Output::graph(&dataset, true)
            .map_err(super::error)?
            .into_python(py)?;
        let data = self
            .host
            .bind(py)
            .call_method1("data", (converted,))?
            .unbind();
        *cached = Some(data.clone_ref(py));
        Ok(data)
    }
}

fn term(record: Record) -> PyResult<Term> {
    terms::term(record).map_err(super::error)
}

fn record(term: &Term) -> PyResult<Record> {
    terms::record(term.clone()).map_err(super::error)
}

fn records(terms: &[Term]) -> PyResult<Vec<Record>> {
    terms.iter().map(record).collect()
}

fn optional(record: Option<Record>) -> PyResult<Option<Term>> {
    record.map(term).transpose()
}

fn named(record: Record) -> PyResult<NamedNode> {
    match term(record)? {
        Term::NamedNode(node) => Ok(node),
        other => Err(pyo3::exceptions::PyValueError::new_err(format!(
            "Extension returned {other} where an IRI is required"
        ))),
    }
}

fn statement((s, p, o): Statement) -> PyResult<Triple> {
    let subject = match term(s)? {
        Term::NamedNode(node) => NamedOrBlankNode::from(node),
        Term::BlankNode(node) => node.into(),
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "Extension changed a statement about {other}"
            )));
        }
    };
    Ok(Triple::new(subject, named(p)?, term(o)?))
}

impl ExtensionHost for PythonExtensions {
    fn function(&self, name: &NamedNode) -> Result<Option<Vec<bool>>> {
        self.call(|py| {
            self.host
                .bind(py)
                .call_method1("function", (name.as_str(),))?
                .extract()
        })
    }

    fn call_function(
        &self,
        data: &dyn ExtensionGraph,
        name: &NamedNode,
        arguments: &[Option<Term>],
    ) -> Result<Option<Term>> {
        self.call(|py| {
            let graph = self.data(py, data)?;
            let given: Vec<Option<Record>> = arguments
                .iter()
                .map(|a| a.as_ref().map(record).transpose())
                .collect::<PyResult<_>>()?;
            let result: Option<Record> = self
                .host
                .bind(py)
                .call_method1("call_function", (graph, name.as_str(), given))?
                .extract()?;
            Ok(optional(result)?.map(|value| {
                // A function may give back a term of the data. That one stays as it is.
                if arguments.contains(&Some(value.clone())) {
                    value
                } else {
                    host_values::in_rdf_syntax(value)
                }
            }))
        })
    }

    fn targets(
        &self,
        data: &dyn ExtensionGraph,
        shape: &Term,
        declaration: &Term,
    ) -> Result<Option<Vec<Term>>> {
        self.call(|py| {
            let graph = self.data(py, data)?;
            let found: Option<Vec<Record>> = self
                .host
                .bind(py)
                .call_method1("targets", (graph, record(shape)?, record(declaration)?))?
                .extract()?;
            found
                .map(|nodes| nodes.into_iter().map(term).collect())
                .transpose()
        })
    }

    fn constrains(&self, shape: &Term) -> Result<bool> {
        self.call(|py| {
            self.host
                .bind(py)
                .call_method1("constrains", (record(shape)?,))?
                .extract()
        })
    }

    fn runs_validator(&self, shape: &Term, component: &NamedNode) -> Result<Option<bool>> {
        self.call(|py| {
            let host = self.host.bind(py);
            // Older versions of pyshacl-turbo only say whether JavaScript runs.
            let runs = if host.hasattr("runs_validator")? {
                host.call_method1("runs_validator", (record(shape)?, component.as_str()))?
                    .extract()?
            } else if host.getattr("js")?.is_truthy()? {
                None
            } else {
                Some(false)
            };
            if runs == Some(false)
                && self
                    .ignored
                    .lock()
                    .expect("ignored constraints lock")
                    .insert((shape.clone(), component.clone()))
            {
                crate::shape_warnings::log_ignored_constraint(py, shape, component);
            }
            Ok(runs)
        })
    }

    fn validate(
        &self,
        data: &dyn ExtensionGraph,
        shape: &Term,
        focus_values: &[(Term, Vec<Term>)],
    ) -> Result<Vec<ExtensionResult>> {
        self.call(|py| {
            let graph = self.data(py, data)?;
            let focus_values: Vec<(Record, Vec<Record>)> = focus_values
                .iter()
                .map(|(focus, values)| Ok((record(focus)?, records(values)?)))
                .collect::<PyResult<_>>()?;
            let results: Vec<PythonResult> = self
                .host
                .bind(py)
                .call_method1("validate", (graph, record(shape)?, focus_values))?
                .extract()?;
            results
                .into_iter()
                .map(|(focus, component, value, path, source, messages, text)| {
                    Ok(ExtensionResult {
                        focus: term(focus)?,
                        component: named(component)?,
                        value: optional(value)?,
                        path: optional(path)?,
                        source_constraint: optional(source)?,
                        messages: messages.into_iter().map(term).collect::<PyResult<_>>()?,
                        text,
                    })
                })
                .collect()
        })
    }

    fn rule(
        &self,
        data: &dyn ExtensionGraph,
        shape: &Term,
        rule: &Term,
        focus: &Term,
    ) -> Result<Option<Vec<GeneralizedTriple>>> {
        self.call(|py| {
            let graph = self.data(py, data)?;
            let triples: Option<Vec<(Record, Record, Record)>> = self
                .host
                .bind(py)
                .call_method1(
                    "rule",
                    (graph, record(shape)?, record(rule)?, record(focus)?),
                )?
                .extract()?;
            triples
                .map(|triples| {
                    triples
                        .into_iter()
                        .map(|(s, p, o)| {
                            Ok(GeneralizedTriple {
                                subject: term(s)?,
                                predicate: named(p)?.into(),
                                object: term(o)?,
                            })
                        })
                        .collect()
                })
                .transpose()
        })
    }

    fn take_changes(&self) -> Result<HostChanges> {
        self.call(|py| {
            let host = self.host.bind(py);
            // Older versions of pyshacl-turbo only write them to the caller's data at the end.
            if !host.hasattr("take_changes")? {
                return Ok(HostChanges::default());
            }
            let (added, removed): (Vec<Statement>, Vec<Statement>) =
                host.call_method0("take_changes")?.extract()?;
            Ok(HostChanges {
                added: added.into_iter().map(statement).collect::<PyResult<_>>()?,
                removed: removed
                    .into_iter()
                    .map(statement)
                    .collect::<PyResult<_>>()?,
            })
        })
    }

    fn facts_about_literals(&self) {
        self.unseen.store(true, Ordering::Relaxed);
    }

    fn data_changed(&self) {
        let outdated = self.data.lock().expect("extension data lock").take();
        // Without the interpreter, PyO3 keeps an object that is dropped in a list for later, and
        // locks that list. A child that was forked meanwhile waits for this lock forever. No
        // lock of ours is held here: another thread could want it while it has the interpreter.
        if let Some(outdated) = outdated {
            Python::attach(|_| drop(outdated));
        }
    }
}
