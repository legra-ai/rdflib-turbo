//! Python transaction handle; its native transaction remains on the session owner.
#[cfg(all(test, feature = "allocation-profiling"))]
use crate::allocation_tests::trace;
use crate::inference::InferenceOptions;
use pyo3::prelude::*;
use std::sync::Arc;

use super::canonical::CanonicalCall;
use super::functions::Registered;
use super::import::Batch;
use super::nt_python_output::nt_python_output;
use super::operations::{Operation, Reply};
use super::output::{Answer, Rdf12Terms};
use super::session::Session;
use super::typed::{QuadInput, TermTuple};
use crate::document::Document;
use crate::{error, format};

#[pyclass(frozen, module = "rdflib_turbo._native")]
pub(crate) struct NativeTransaction {
    pub(super) session: Arc<Session>,
}

impl NativeTransaction {
    pub(crate) fn conformance_request(&self) -> turbo_conformance::Request {
        self.session.policy().request().clone()
    }

    /// The document in `source`. Bytes that cannot be decoded doom the
    /// transaction, as every other error of a document does.
    fn document(&self, source: &Bound<'_, PyAny>, encoding: Option<&str>) -> PyResult<Document> {
        let document = Document::extract(source, encoding);
        if document.is_err() && source.is_instance_of::<pyo3::types::PyBytes>() {
            source
                .py()
                .detach(|| self.session.finish(false))
                .map_err(error)?;
        }
        document
    }
}

#[pymethods]
impl NativeTransaction {
    #[getter]
    fn conformance(&self) -> crate::conformance::ConformanceInfo {
        self.session.policy().info()
    }

    fn require_conformance(&self, py: Python<'_>, conformance: &Bound<'_, PyAny>) -> PyResult<()> {
        let result: PyResult<()> = (|| {
            let source = conformance.cast::<pyo3::types::PyString>()?;
            self.session.policy().require(source.to_str()?)
        })();
        if result.is_err() {
            py.detach(|| self.session.finish(false)).map_err(error)?;
        }
        result
    }
    fn insert_terms(
        &self,
        py: Python<'_>,
        subject: TermTuple,
        predicate: TermTuple,
        object: TermTuple,
        graph: Option<TermTuple>,
    ) -> PyResult<()> {
        py.detach(|| {
            self.session
                .execute(Operation::InsertTerms(Box::new(QuadInput::new(
                    subject, predicate, object, graph,
                ))))
        })
        .map(|_| ())
        .map_err(error)
    }

    /// Insert the rows that `insert_terms` would insert one by one, in one step.
    fn insert_rows(
        &self,
        py: Python<'_>,
        rows: Vec<(TermTuple, TermTuple, TermTuple, Option<TermTuple>)>,
    ) -> PyResult<()> {
        py.detach(|| {
            let rows = rows
                .into_iter()
                .map(|(subject, predicate, object, graph)| {
                    QuadInput::new(subject, predicate, object, graph)
                })
                .collect();
            self.session
                .execute(Operation::ImportBatch(Batch::Terms(rows)))
        })
        .map(|_| ())
        .map_err(error)
    }

    #[pyo3(signature = (graph=None, *, into_default=false))]
    fn fork_graph(
        &self,
        py: Python<'_>,
        graph: Option<String>,
        into_default: bool,
    ) -> PyResult<super::NativeStore> {
        let placement = super::fork::Placement::from_flag(into_default);
        py.detach(|| self.session.execute(Operation::ForkGraph(graph, placement)))
            .map(|reply| super::NativeStore::from_copy_reply(reply, self.session.policy()))
            .map_err(error)
    }

    fn count_pattern(&self, py: Python<'_>, source: String) -> PyResult<usize> {
        py.detach(|| match self.session.execute(Operation::Count(source))? {
            Reply::Count(count) => Ok(count),
            _ => unreachable!("native graph count reply type"),
        })
        .map_err(error)
    }
    #[pyo3(signature = (source, rdf_format, base, graph, encoding=None))]
    #[allow(clippy::too_many_arguments)]
    fn load_graph(
        &self,
        py: Python<'_>,
        source: &Bound<'_, PyAny>,
        rdf_format: &str,
        base: Option<String>,
        graph: String,
        encoding: Option<&str>,
    ) -> PyResult<String> {
        let format = match format(rdf_format) {
            Ok(format) => format,
            Err(cause) => {
                py.detach(|| self.session.finish(false)).map_err(error)?;
                return Err(cause);
            }
        };
        let source = self.document(source, encoding)?;
        py.detach(|| {
            match self.session.execute(Operation::LoadGraph {
                source,
                format,
                base,
                graph,
            })? {
                Reply::Text(text) => Ok(text),
                _ => unreachable!("native graph load reply type"),
            }
        })
        .map_err(error)
    }
    fn named_graphs(&self, py: Python<'_>) -> PyResult<String> {
        py.detach(|| match self.session.execute(Operation::Graphs)? {
            Reply::Text(text) => Ok(text),
            _ => unreachable!("native graph names reply type"),
        })
        .map_err(error)
    }

    fn contains_named_graph(&self, py: Python<'_>, source: TermTuple) -> PyResult<bool> {
        py.detach(
            || match self.session.execute(Operation::ContainsGraph(source))? {
                Reply::Bool(value) => Ok(value),
                _ => unreachable!("native graph membership reply type"),
            },
        )
        .map_err(error)
    }

    #[pyo3(signature = (graph))]
    fn graph_len(&self, py: Python<'_>, graph: Option<TermTuple>) -> PyResult<usize> {
        py.detach(|| match self.session.execute(Operation::GraphLen(graph))? {
            Reply::Count(value) => Ok(value),
            _ => unreachable!("native graph cardinality reply type"),
        })
        .map_err(error)
    }

    fn change_graph(&self, py: Python<'_>, source: String, remove: bool) -> PyResult<()> {
        py.detach(|| {
            self.session
                .execute(Operation::Graph(source, remove))
                .map(|_| ())
        })
        .map_err(error)
    }
    fn commit(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| self.session.finish(true)).map_err(error)
    }

    fn rollback(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| self.session.finish(false)).map_err(error)
    }

    fn __len__(&self, py: Python<'_>) -> PyResult<usize> {
        py.detach(|| match self.session.execute(Operation::Len)? {
            Reply::Count(value) => Ok(value),
            _ => unreachable!("native transaction reply type"),
        })
        .map_err(error)
    }

    #[pyo3(signature = (source, rdf_format, base=None))]
    fn load(
        &self,
        py: Python<'_>,
        source: &Bound<'_, PyAny>,
        rdf_format: &str,
        base: Option<String>,
    ) -> PyResult<Vec<String>> {
        let format = match format(rdf_format) {
            Ok(format) => format,
            Err(cause) => {
                py.detach(|| self.session.finish(false)).map_err(error)?;
                return Err(cause);
            }
        };
        let source = self.document(source, None)?;
        py.detach(|| {
            self.session
                .execute(Operation::Load {
                    source,
                    format,
                    base,
                })
                .map(Reply::into_warnings)
        })
        .map_err(error)
    }

    #[pyo3(signature = (mode, destination=None, *, axiomatic_triples=false, datatype_axioms=false, prior_error_messages=None, output="generalized"))]
    #[allow(clippy::too_many_arguments)]
    fn infer(
        &self,
        py: Python<'_>,
        mode: String,
        destination: Option<String>,
        axiomatic_triples: bool,
        datatype_axioms: bool,
        prior_error_messages: Option<Vec<String>>,
        output: &str,
    ) -> PyResult<crate::inference::InferenceOutcome> {
        let options = match InferenceOptions::requested(axiomatic_triples, datatype_axioms, output)
        {
            Ok(options) => options,
            Err(failure) => {
                py.detach(|| self.session.finish(false)).map_err(error)?;
                return Err(error(failure));
            }
        };
        let (request, publisher) =
            match crate::inference::InferenceRequest::capture(py, prior_error_messages, options) {
                Ok(request) => request,
                Err(failure) => {
                    py.detach(|| self.session.finish(false)).map_err(error)?;
                    return Err(failure);
                }
            };
        let result = py.detach(|| {
            match self
                .session
                .execute(Operation::Infer(mode, destination, request))?
            {
                Reply::Inference(outcome) => Ok(outcome),
                _ => unreachable!("native inference reply type"),
            }
        });
        publisher.complete(py, result)
    }

    #[pyo3(signature = (mode, graphs, *, axiomatic_triples=false, datatype_axioms=false, prior_error_messages=None, output="generalized"))]
    #[allow(clippy::too_many_arguments)]
    fn infer_graph(
        &self,
        py: Python<'_>,
        mode: String,
        graphs: (Option<String>, String),
        axiomatic_triples: bool,
        datatype_axioms: bool,
        prior_error_messages: Option<Vec<String>>,
        output: &str,
    ) -> PyResult<crate::inference::InferenceOutcome> {
        #[cfg(all(test, feature = "allocation-profiling"))]
        trace::mark("native_transaction_enter", 0, (0, 0));
        let (source_graph, destination_graph) = graphs;
        let options = match InferenceOptions::requested(axiomatic_triples, datatype_axioms, output)
        {
            Ok(options) => options,
            Err(failure) => {
                py.detach(|| self.session.finish(false)).map_err(error)?;
                return Err(error(failure));
            }
        };
        let (request, publisher) =
            match crate::inference::InferenceRequest::capture(py, prior_error_messages, options) {
                Ok(request) => request,
                Err(failure) => {
                    py.detach(|| self.session.finish(false)).map_err(error)?;
                    return Err(failure);
                }
            };
        #[cfg(all(test, feature = "allocation-profiling"))]
        trace::mark("native_capture_done", 0, (0, 0));
        let result = py.detach(|| {
            match self.session.execute(Operation::InferGraph {
                mode,
                source: source_graph,
                destination: destination_graph,
                request,
            })? {
                Reply::Inference(outcome) => Ok(outcome),
                _ => unreachable!("native scoped inference reply type"),
            }
        });
        #[cfg(all(test, feature = "allocation-profiling"))]
        trace::mark("native_execute_done", 0, (0, 0));
        publisher.complete(py, result)
    }

    #[pyo3(signature = (source, bindings=None, graph=None, union=false, functions=None))]
    fn update(
        &self,
        py: Python<'_>,
        source: String,
        bindings: Option<String>,
        graph: Option<String>,
        union: bool,
        functions: Option<Registered>,
    ) -> PyResult<Option<super::update::Needs>> {
        Registered::run_in(functions, py, &self.session, |functions| match graph {
            Some(graph) => Operation::UpdateGraph(source, graph, bindings, functions),
            None if union => Operation::UpdateUnion(source, bindings, functions),
            None => Operation::Update(source, bindings, functions),
        })
        .map(|reply| match reply {
            Reply::Needs(needs) => Some(needs),
            _ => None,
        })
    }

    /// Run the operations from `start` up to `stop` of an update request.
    #[pyo3(signature = (source, bindings, graph, union, start, stop, functions=None))]
    #[allow(clippy::too_many_arguments)]
    fn update_part(
        &self,
        py: Python<'_>,
        source: String,
        bindings: Option<String>,
        graph: Option<String>,
        union: bool,
        start: usize,
        stop: usize,
        functions: Option<Registered>,
    ) -> PyResult<()> {
        let part = super::update::Part {
            source,
            graph,
            union,
            bindings,
            range: start..stop,
        };
        Registered::run_in(functions, py, &self.session, |functions| {
            Operation::UpdatePart(part, functions)
        })
        .map(|_| ())
    }

    #[pyo3(signature = (source, graph=None, union=false, bindings=None))]
    fn query_prepared(
        &self,
        py: Python<'_>,
        source: String,
        graph: Option<String>,
        union: bool,
        bindings: Option<String>,
    ) -> PyResult<Answer> {
        let reply = py
            .detach(|| {
                self.session
                    .execute(Operation::QueryPrepared(source, graph, union, bindings))
            })
            .map_err(error)?;
        match reply {
            Reply::Query(kind, output) => Ok((kind, output.into_python(self.session.policy()))),
            _ => unreachable!("native prepared query reply type"),
        }
    }

    #[pyo3(signature = (source, default_union=false, bindings=None, functions=None))]
    fn query(
        &self,
        py: Python<'_>,
        source: String,
        default_union: bool,
        bindings: Option<String>,
        functions: Option<Registered>,
    ) -> PyResult<Answer> {
        let reply = Registered::run_in(functions, py, &self.session, |functions| {
            Operation::Query(source, default_union, bindings, functions)
        })?;
        match reply {
            Reply::Query(kind, output) => Ok((kind, output.into_python(self.session.policy()))),
            _ => unreachable!("native transaction reply type"),
        }
    }

    fn _canonical(
        &self,
        py: Python<'_>,
        scope: (bool, Option<TermTuple>),
        request: (&str, u64, &str, &str),
    ) -> PyResult<Py<PyAny>> {
        py.detach(|| CanonicalCall::new(scope, request).on_transaction(&self.session))
            .map_err(error)?
            .into_python(py)
    }

    fn dump(&self, py: Python<'_>, rdf_format: &str) -> PyResult<String> {
        let format = match format(rdf_format) {
            Ok(format) => format,
            Err(cause) => {
                py.detach(|| self.session.finish(false)).map_err(error)?;
                return Err(cause);
            }
        };
        py.detach(|| match self.session.execute(Operation::Dump(format))? {
            Reply::Text(text) => Ok(text),
            _ => unreachable!("native transaction reply type"),
        })
        .map_err(error)
    }

    fn rdf12_terms(&self, py: Python<'_>, graph: Option<String>) -> PyResult<Rdf12Terms> {
        py.detach(
            || match self.session.execute(Operation::Rdf12Terms(graph))? {
                Reply::Rdf12Terms(found) => Ok(found),
                _ => unreachable!("native RDF 1.2 terms reply type"),
            },
        )
        .map_err(error)
    }

    #[pyo3(signature = (graph, as_bytes=false))]
    fn _dump_graph_nt(
        &self,
        py: Python<'_>,
        graph: Option<TermTuple>,
        as_bytes: bool,
    ) -> PyResult<Py<PyAny>> {
        let text = py
            .detach(
                || match self.session.execute(Operation::DumpGraphNt(graph))? {
                    Reply::GraphNt(output) => Ok(output),
                    _ => unreachable!("native transaction graph output reply type"),
                },
            )
            .map_err(error)?;
        nt_python_output(py, text, as_bytes)
    }

    fn remove_pattern(&self, py: Python<'_>, source: String) -> PyResult<()> {
        py.detach(|| self.session.execute(Operation::Remove(source)).map(|_| ()))
            .map_err(error)
    }

    fn match_quads(&self, py: Python<'_>, source: String) -> PyResult<String> {
        py.detach(|| match self.session.execute(Operation::Match(source))? {
            Reply::Text(text) => Ok(text),
            _ => unreachable!("native quad match reply type"),
        })
        .map_err(error)
    }

    fn match_context_quads(&self, py: Python<'_>, source: String) -> PyResult<String> {
        py.detach(
            || match self.session.execute(Operation::MatchContexts(source))? {
                Reply::Text(text) => Ok(text),
                _ => unreachable!("native scoped context match reply type"),
            },
        )
        .map_err(error)
    }

    #[pyo3(signature = (source, graph, bindings=None, functions=None))]
    fn query_graph(
        &self,
        py: Python<'_>,
        source: String,
        graph: String,
        bindings: Option<String>,
        functions: Option<Registered>,
    ) -> PyResult<Answer> {
        let reply = Registered::run_in(functions, py, &self.session, |functions| {
            Operation::QueryGraph(source, graph, bindings, functions)
        })?;
        match reply {
            Reply::Query(kind, output) => Ok((kind, output.into_python(self.session.policy()))),
            _ => unreachable!("native graph query reply type"),
        }
    }
}
