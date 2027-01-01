//! The `#[pymethods]` boundary of [`NativeStore`].

use std::sync::Arc;

use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;
use pyo3::types::PyBytes;

use super::canonical::CanonicalCall;
use super::functions::Registered;
use super::native_store::NativeStore;
use super::nt_python_output::nt_python_output;
use super::operations::{Operation, runtime};
use super::session::{Session, lock};
use super::shacl_read;
use super::transaction::NativeTransaction;
use super::typed::{QuadInput, TermTuple};
use super::{
    changes, context_read, fork, import, input_terms, output, pattern, pickled, prepared_changes,
    quad_read, read_input, term_output, union_read,
};
use crate::document::Document;
use crate::inference::InferenceOptions;
use crate::{error, format};

#[pymethods]
impl NativeStore {
    #[pyo3(signature = (mode, graphs, factories, *, options=(false, false), prior_error_messages=None, output="generalized"))]
    #[allow(clippy::too_many_arguments)]
    fn _prepare_inference_changes(
        &self,
        py: Python<'_>,
        mode: String,
        graphs: (Option<String>, String),
        factories: Py<term_output::NativeTermFactories>,
        options: (bool, bool),
        prior_error_messages: Option<Vec<String>>,
        output: &str,
    ) -> PyResult<prepared_changes::NativePreparedInferenceChanges> {
        self.prepare_inference_changes_for(
            py,
            mode,
            graphs,
            factories,
            InferenceOptions::requested(options.0, options.1, output).map_err(error)?,
            prior_error_messages,
        )
    }

    #[pyo3(signature = (mode, graphs, factories, *, options=(false, false), prior_error_messages=None))]
    fn _infer_changes(
        &self,
        py: Python<'_>,
        mode: String,
        graphs: (Option<String>, String),
        factories: Py<term_output::NativeTermFactories>,
        options: (bool, bool),
        prior_error_messages: Option<Vec<String>>,
    ) -> PyResult<changes::NativeInferenceChanges> {
        self.infer_changes_for(py, mode, graphs, factories, options, prior_error_messages)
    }

    #[staticmethod]
    #[pyo3(signature = (records, declared_graphs, inputs, *, conformance="current"))]
    fn from_records(
        py: Python<'_>,
        records: &Bound<'_, PyAny>,
        declared_graphs: &Bound<'_, PyAny>,
        inputs: Py<input_terms::NativeInputTerms>,
        conformance: &str,
    ) -> PyResult<Self> {
        let policy = Arc::new(crate::conformance::Policy::resolve(conformance)?);
        import::from_records(py, records, declared_graphs, inputs.bind(py).get(), policy)
    }

    #[pyo3(signature = (advanced, numeric_booleans, namespaces, graph, *, _policy, conditional_shapes=false, use_shapes=Vec::new()))]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile_shapes(
        &self,
        py: Python<'_>,
        advanced: bool,
        numeric_booleans: bool,
        namespaces: Vec<(String, String)>,
        graph: Option<&str>,
        _policy: Py<shacl_bindings::NativeRegexPolicy>,
        conditional_shapes: bool,
        use_shapes: Vec<shacl_bindings::Selected>,
    ) -> PyResult<shacl_bindings::PyCompiledShapes> {
        let graph = graph.map(pattern::graph).transpose().map_err(error)?;
        let policy = shacl_bindings::compilation_policy(py, _policy)?;
        let result = py.detach(|| {
            let store = self.snapshot()?;
            let source =
                pyshacl_turbo_engine::IndexedShapesSource::new(store.read_snapshot(), graph);
            let program = pyshacl_turbo_engine::CompiledShapes::compile_options_with_host_policy(
                source,
                pyshacl_turbo_engine::CompileOptions {
                    advanced,
                    numeric_booleans,
                    conditional_shapes,
                    use_shapes: shacl_bindings::selected_terms(use_shapes)?,
                },
                &namespaces,
                shacl_bindings::python_decimal_digit,
                policy.scalar(),
                policy.resolver(),
            )?;
            Ok::<_, crate::Error>(shacl_bindings::PyCompiledShapes::from_program(
                program,
                self.policy()?.request().clone(),
            ))
        });
        let shapes = policy.finish_with(result, error)?;
        shacl_bindings::log_shape_warnings(py, &shapes.shared_program());
        Ok(shapes)
    }

    pub(super) fn insert_terms(
        &self,
        py: Python<'_>,
        subject: TermTuple,
        predicate: TermTuple,
        object: TermTuple,
        graph: Option<TermTuple>,
    ) -> PyResult<()> {
        py.detach(|| {
            self.mutate(Operation::InsertTerms(Box::new(QuadInput::new(
                subject, predicate, object, graph,
            ))))
        })
        .map_err(error)
    }

    #[pyo3(signature = (subject, predicate, object, graph))]
    fn contains_terms(
        &self,
        py: Python<'_>,
        subject: read_input::TermTuple,
        predicate: read_input::TermTuple,
        object: read_input::TermTuple,
        graph: Option<read_input::TermTuple>,
    ) -> PyResult<bool> {
        self.contains_term_tuples(py, subject, predicate, object, graph)
    }

    fn contains_pattern<'py>(
        &self,
        py: Python<'py>,
        pattern: &Bound<'py, PyAny>,
        context: &Bound<'py, PyAny>,
        inputs: Py<input_terms::NativeInputTerms>,
    ) -> PyResult<bool> {
        self.contains_staged_pattern(py, pattern, context, inputs)
    }

    fn matches_pattern<'py>(
        &self,
        py: Python<'py>,
        pattern: &Bound<'py, PyAny>,
        context: &Bound<'py, PyAny>,
        inputs: Py<input_terms::NativeInputTerms>,
    ) -> PyResult<bool> {
        self.matches_staged_pattern(py, pattern, context, inputs)
    }

    #[pyo3(signature = (pattern, factories, *, scope=None))]
    fn read_union(
        &self,
        py: Python<'_>,
        pattern: read_input::Pattern,
        factories: Py<term_output::NativeTermFactories>,
        scope: Option<(String, Option<read_input::TermTuple>)>,
    ) -> PyResult<union_read::FirstBatch> {
        self.first_union_batch(py, pattern, factories, scope)
    }

    fn read_contexts(
        &self,
        py: Python<'_>,
        pattern: read_input::Pattern,
        factories: Py<term_output::NativeTermFactories>,
    ) -> PyResult<context_read::FirstBatch> {
        self.first_context_batch(py, pattern, factories)
    }

    fn read_quads(
        &self,
        py: Python<'_>,
        pattern: read_input::Pattern,
        scope: (String, Option<read_input::TermTuple>),
        factories: Py<term_output::NativeTermFactories>,
    ) -> PyResult<quad_read::FirstBatch> {
        self.first_quad_batch(py, pattern, scope, factories)
    }

    fn read_pattern(
        &self,
        py: Python<'_>,
        pattern: read_input::Pattern,
        graph: Option<read_input::TermTuple>,
        mask: u8,
        factories: Py<term_output::NativeTermFactories>,
    ) -> PyResult<term_output::FirstBatch> {
        self.first_pattern_batch(py, pattern, graph, mask, factories)
    }

    #[new]
    #[pyo3(signature = (path=None, *, conformance="current", read_only=false))]
    pub(super) fn new(
        py: Python<'_>,
        path: Option<String>,
        conformance: &str,
        read_only: bool,
    ) -> PyResult<Self> {
        let policy = Arc::new(crate::conformance::Policy::resolve(conformance)?);
        py.detach(|| Self::open_with_policy(path, read_only, policy))
            .map_err(error)
    }

    #[getter]
    fn conformance(&self) -> PyResult<crate::conformance::ConformanceInfo> {
        Ok(self.policy().map_err(error)?.info())
    }

    fn require_conformance(&self, conformance: &str) -> PyResult<()> {
        self.policy().map_err(error)?.require(conformance)
    }

    #[pyo3(signature = (graph=None, *, into_default=false))]
    pub(super) fn fork_graph(
        &self,
        py: Python<'_>,
        graph: Option<String>,
        into_default: bool,
    ) -> PyResult<Self> {
        py.detach(|| {
            let graph = graph.as_deref().map(pattern::graph).transpose()?;
            let store = self.snapshot()?;
            let copied = fork::copy_graph(
                &shacl_read::CommittedGraph(store.read_snapshot()),
                graph,
                fork::Placement::from_flag(into_default),
            )?;
            Ok(Self::from_store_with_policy(copied, self.policy()?))
        })
        .map_err(error)
    }

    /// The committed content for a pickle; [`Self::from_pickled`] reads it (ADR 0099).
    fn pickled(&self, py: Python<'_>) -> PyResult<Py<PyBytes>> {
        let bytes = py
            .detach(|| {
                let store = shacl_read::CommittedGraph(self.snapshot()?.read_snapshot());
                pickled::write(&store, self.policy()?.request().original())
            })
            .map_err(error)?;
        Ok(PyBytes::new(py, &bytes).unbind())
    }

    #[staticmethod]
    fn from_pickled(py: Python<'_>, source: PyBackedBytes) -> PyResult<Self> {
        let (store, conformance) = py.detach(|| pickled::read(&source)).map_err(error)?;
        let policy = Arc::new(crate::conformance::Policy::resolve(&conformance)?);
        Ok(Self::from_store_with_policy(store, policy))
    }

    pub(super) fn ensure_open(&self) -> PyResult<()> {
        self.snapshot().map(|_| ()).map_err(error)
    }

    pub(super) fn close(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| lock(&self.control)?.close()).map_err(error)
    }

    /// Close under the open transaction of the caller (ADR 0094).
    fn _retire(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| lock(&self.control)?.retire()).map_err(error)
    }

    pub(super) fn __len__(&self, py: Python<'_>) -> PyResult<usize> {
        py.detach(|| self.snapshot()?.len().map_err(runtime))
            .map_err(error)
    }

    pub(super) fn transaction(&self, py: Python<'_>) -> PyResult<NativeTransaction> {
        py.detach(|| {
            Session::start(self.control.clone()).map(|session| NativeTransaction {
                session: Arc::new(session),
            })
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
        let format = format(rdf_format)?;
        let source = Document::extract(source, None)?;
        py.detach(|| {
            self.load_document(Operation::Load {
                source,
                format,
                base,
            })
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
        self.infer_inline(
            py,
            mode,
            destination,
            InferenceOptions::requested(axiomatic_triples, datatype_axioms, output)
                .map_err(error)?,
            prior_error_messages,
        )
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
        self.infer_graph_inline(
            py,
            mode,
            graphs,
            InferenceOptions::requested(axiomatic_triples, datatype_axioms, output)
                .map_err(error)?,
            prior_error_messages,
        )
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
        Registered::run(functions, py, |functions| {
            self.run_update(match graph {
                Some(graph) => Operation::UpdateGraph(source, graph, bindings, functions),
                None if union => Operation::UpdateUnion(source, bindings, functions),
                None => Operation::Update(source, bindings, functions),
            })
        })
    }

    #[pyo3(signature = (source, graph=None, union=false, bindings=None))]
    fn query_prepared(
        &self,
        py: Python<'_>,
        source: &str,
        graph: Option<&str>,
        union: bool,
        bindings: Option<&str>,
    ) -> PyResult<output::Answer> {
        py.detach(|| self.prepared_query_output(source, graph, union, bindings))
            .map_err(error)
    }

    #[pyo3(signature = (source, default_union=false, bindings=None, functions=None))]
    fn query(
        &self,
        py: Python<'_>,
        source: &str,
        default_union: bool,
        bindings: Option<&str>,
        functions: Option<Registered>,
    ) -> PyResult<output::Answer> {
        Registered::run(functions, py, |functions| {
            output::or_service(self.query_text_output(source, default_union, bindings, functions))
        })
    }

    fn dump(&self, py: Python<'_>, rdf_format: &str) -> PyResult<String> {
        let format = format(rdf_format)?;
        py.detach(|| output::dump(self.snapshot()?.iter(), format))
            .map_err(error)
    }

    fn rdf12_terms(&self, py: Python<'_>, graph: Option<&str>) -> PyResult<output::Rdf12Terms> {
        py.detach(|| self.first_rdf12_terms(graph)).map_err(error)
    }

    #[pyo3(signature = (graph, as_bytes=false))]
    fn _dump_graph_nt(
        &self,
        py: Python<'_>,
        graph: Option<TermTuple>,
        as_bytes: bool,
    ) -> PyResult<Py<PyAny>> {
        let text = py.detach(|| self.graph_nt_output(graph)).map_err(error)?;
        nt_python_output(py, text, as_bytes)
    }

    fn _canonical(
        &self,
        py: Python<'_>,
        scope: (bool, Option<TermTuple>),
        request: (&str, u64, &str, &str),
    ) -> PyResult<Py<PyAny>> {
        py.detach(|| CanonicalCall::new(scope, request).on_store(self))
            .map_err(error)?
            .into_python(py)
    }

    fn named_graphs(&self, py: Python<'_>) -> PyResult<String> {
        py.detach(|| self.named_graphs_json()).map_err(error)
    }

    fn contains_named_graph(
        &self,
        py: Python<'_>,
        source: read_input::TermTuple,
    ) -> PyResult<bool> {
        py.detach(|| self.has_named_graph(&source)).map_err(error)
    }

    #[pyo3(signature = (graph))]
    fn graph_len(&self, py: Python<'_>, graph: Option<read_input::TermTuple>) -> PyResult<usize> {
        py.detach(|| self.graph_size(&graph)).map_err(error)
    }

    fn change_graph(&self, py: Python<'_>, source: String, remove: bool) -> PyResult<()> {
        py.detach(|| self.mutate(Operation::Graph(source, remove)))
            .map_err(error)
    }

    fn remove_pattern(&self, py: Python<'_>, source: String) -> PyResult<()> {
        py.detach(|| self.mutate(Operation::Remove(source)))
            .map_err(error)
    }

    fn match_quads(&self, py: Python<'_>, source: &str) -> PyResult<String> {
        py.detach(|| self.matching_quads(source)).map_err(error)
    }

    fn count_pattern(&self, py: Python<'_>, source: &str) -> PyResult<usize> {
        py.detach(|| self.pattern_count(source)).map_err(error)
    }

    #[pyo3(signature = (source, graph, bindings=None, functions=None))]
    fn query_graph(
        &self,
        py: Python<'_>,
        source: &str,
        graph: &str,
        bindings: Option<&str>,
        functions: Option<Registered>,
    ) -> PyResult<output::Answer> {
        Registered::run(functions, py, |functions| {
            output::or_service(self.graph_query_output(source, graph, bindings, functions))
        })
    }
}
