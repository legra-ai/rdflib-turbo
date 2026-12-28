mod comparison;
pub mod conformance;
pub use comparison::{
    ComparisonHost, ComparisonInvocation, ComparisonPublisher, NativeValueComparisonPolicy,
    SourceComparisonInvocation, SourceComparisonPublisher, capture_comparison, comparison_error,
    comparison_host,
};
mod boolean_input;
mod boolean_validation;
mod canonical;
mod extension_host;
mod host_values;
#[cfg(test)]
mod host_values_tests;
#[cfg(test)]
mod provider_tests;
mod regex_policy;
#[cfg(test)]
mod regex_policy_tests;
mod selected_report;
mod shape_terms;
mod shape_warnings;
pub use shape_warnings::log_shape_warnings;
mod terms;

use std::sync::Arc;

use pyo3::exceptions::{PyNotImplementedError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{
    CompileOptions, CompiledShapes, DeclarationKind, Error, Options, RdfSyntax, RegexPolicy,
    parse_dataset, parse_graph, serialize_graph,
};
use turbo_rdf_io::{DocumentParser, DocumentWriter, ParseError, UnknownSyntax, WriteError};

pub use regex_policy::{
    NativeRegexPolicy, RegexCompilationPolicy, compilation_policy, registered_regex_policy,
};

pub mod host_unicode;
pub use host_unicode::decimal as python_decimal_digit;

pyo3::create_exception!(_native, ValidationFailure, PyValueError);
pyo3::create_exception!(_native, ShapeLoadFailure, PyValueError);
pyo3::create_exception!(_native, ConstraintLoadFailure, PyValueError);
pyo3::create_exception!(_native, ReportableRuntimeFailure, PyRuntimeError);
// A declaration in the shapes graph that cannot be used. These are the classes
// that callers already catch, one for each kind of declaration.
pyo3::create_exception!(_native, MalformedDeclaration, PyValueError);
pyo3::create_exception!(_native, MalformedShape, MalformedDeclaration);
pyo3::create_exception!(_native, MalformedConstraint, MalformedDeclaration);
pyo3::create_exception!(_native, MalformedRule, MalformedDeclaration);
pyo3::create_exception!(_native, UnknownRuleType, PyNotImplementedError);

/// The Python exception for a declaration of this kind.
pub fn malformed(kind: DeclarationKind, message: String) -> PyErr {
    match kind {
        DeclarationKind::Shape => MalformedShape::new_err(message),
        DeclarationKind::Constraint => MalformedConstraint::new_err(message),
        DeclarationKind::Rule => MalformedRule::new_err(message),
        DeclarationKind::RuleType => UnknownRuleType::new_err(message),
        _ => MalformedDeclaration::new_err(message),
    }
}

fn error(error: Error) -> PyErr {
    match error {
        Error::Comparison(failure) => Python::attach(|py| comparison_error(py, failure)),
        Error::ValidationFailure(_) => ValidationFailure::new_err(error.to_string()),
        Error::ShapeLoad { message, link } => ShapeLoadFailure::new_err((message, link)),
        Error::ConstraintLoad { message, link } => ConstraintLoadFailure::new_err((message, link)),
        Error::TypeError(message) => PyTypeError::new_err(message),
        Error::Unsupported(_) => PyNotImplementedError::new_err(error.to_string()),
        Error::Invalid(_) | Error::RecursiveList => PyValueError::new_err(error.to_string()),
        Error::Malformed { kind, message } => malformed(kind, message),
        Error::Runtime(_) => ReportableRuntimeFailure::new_err(error.to_string()),
        _ => PyRuntimeError::new_err(error.to_string()),
    }
}

/// A focus node or shape selected by the caller: an IRI string, or any RDF
/// term as an exact term record `(kind, value, datatype, language)`.
///
/// Python passes it directly, or within the JSON settings of a native graph.
#[derive(FromPyObject, serde::Deserialize)]
#[serde(untagged, expecting = "expected an IRI or a term record")]
pub enum Selected {
    Iri(String),
    Term(terms::Record),
}

pub fn selected_terms(values: Vec<Selected>) -> pyshacl_turbo_engine::Result<Vec<Term>> {
    values
        .into_iter()
        .map(|value| match value {
            Selected::Iri(iri) => NamedNode::new(iri)
                .map(Term::from)
                .map_err(|e| Error::Invalid(e.to_string())),
            Selected::Term(record) => terms::term(record),
        })
        .collect()
}

/// An RDF syntax name accepted at the Python boundary, resolved before any parse.
pub struct InputFormat {
    rdf: RdfSyntax,
    store_strings: bool,
}

impl InputFormat {
    /// Parse one complete document in this syntax into an exact-term dataset.
    pub fn parse(&self, source: &str, base: Option<&str>) -> pyshacl_turbo_engine::Result<Dataset> {
        if self.store_strings {
            pyshacl_turbo_engine::parse_store_snapshot(source)
        } else {
            parse_dataset(source, self.rdf, base)
        }
    }

    /// Resolve a Python-facing syntax name; unknown names are `NotImplementedError`.
    pub fn named(name: &str) -> PyResult<Self> {
        let store_strings = name == "oxigraph-nquads";
        let rdf = if store_strings { "nquads" } else { name }
            .parse()
            .map_err(|error: UnknownSyntax| PyNotImplementedError::new_err(error.to_string()))?;
        Ok(Self { rdf, store_strings })
    }
}

/// Why one document could not be rewritten as N-Quads.
#[derive(Debug, thiserror::Error)]
enum DocumentError {
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Write(WriteError),
}

#[pyfunction]
fn parse_rdf(
    py: Python<'_>,
    source: &str,
    rdf_format: &str,
    base: Option<&str>,
) -> PyResult<(String, Vec<(String, String)>)> {
    let format = InputFormat::named(rdf_format)?;
    let (output, found) = py.detach(|| {
        let value_error = |error: &dyn std::fmt::Display| PyValueError::new_err(error.to_string());
        let mut writer = DocumentWriter::new(RdfSyntax::NQuads);
        let found = DocumentParser::new(format.rdf)
            .with_base_iri(base)
            .without_formula_statements()
            .parse(source, |quad| {
                if format.store_strings {
                    writer.write(&pyshacl_turbo_engine::store_quad(quad.into_owned()))
                } else {
                    writer.write(quad)
                }
                .map_err(DocumentError::Write)
            })
            .map_err(|error: DocumentError| value_error(&error))?;
        let output = writer.finish().map_err(|error| value_error(&error))?;
        Ok::<_, PyErr>((output, found))
    })?;
    log_ignored(py, found.warnings);
    Ok((output, found.prefixes))
}

/// Warn in Python's log of what the document had that was ignored. It has been
/// read, so an error of the log is no error of the document.
fn log_ignored(py: Python<'_>, warnings: Vec<String>) {
    if !warnings.is_empty() {
        let _logged = py
            .import("rdflib_turbo._ignored")
            .and_then(|log| log.call_method1("log_ignored", (warnings,)));
    }
}

#[pyfunction]
fn additions(
    py: Python<'_>,
    before: &Bound<'_, PyAny>,
    rdf_format: &str,
    after: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let direct = !after.is_instance_of::<pyo3::types::PyString>();
    let before = terms::Input::read(before, rdf_format, None)?;
    let after = terms::Input::read(after, if direct { "terms" } else { "nquads" }, None)?;
    let output = py
        .detach(|| {
            before.with_readonly(|before| {
                let after = after.parse()?;
                let mut additions = Dataset::new();
                for quad in after.iter() {
                    if !before.contains(quad)? {
                        additions.insert(quad);
                    }
                }
                terms::Output::graph(&additions, direct)
            })
        })
        .map_err(error)?;
    output.into_python(py)
}

#[pyfunction]
fn inoculate(py: Python<'_>, source: &str, rdf_format: &str, ontology: &str) -> PyResult<String> {
    let rdf_format = InputFormat::named(rdf_format)?;
    py.detach(|| {
        let mut data = rdf_format.parse(source, None)?;
        let ontology = parse_graph(ontology, RdfSyntax::NTriples, None)?;
        pyshacl_turbo_engine::inoculate(&mut data, &ontology);
        serialize_graph(&data)
    })
    .map_err(error)
}

#[pyfunction]
fn query(py: Python<'_>, source: &str, rdf_format: &str, query: &str) -> PyResult<String> {
    use pyshacl_turbo_engine::oxigraph::sparql::QueryResults;
    use serde_json::json;
    let rdf_format = InputFormat::named(rdf_format)?;
    py.detach(|| {
        let mut data = rdf_format.parse(source, None)?;
        let default: Vec<_> = data
            .iter()
            .map(|q| Quad::new(q.subject, q.predicate, q.object, GraphName::DefaultGraph))
            .collect();
        data.extend(default);
        let result = match pyshacl_turbo_engine::evaluate_query(&data, &data, query, &[])? {
            QueryResults::Solutions(solutions) => {
                let variables: Vec<_> = solutions
                    .variables()
                    .iter()
                    .map(|v| v.as_str().to_owned())
                    .collect();
                let mut rows = Vec::new();
                for solution in solutions {
                    let row: serde_json::Map<_, _> = solution?
                        .iter()
                        .map(|(variable, value)| {
                            Ok((variable.as_str().to_owned(), query_result_term(value)?))
                        })
                        .collect::<pyshacl_turbo_engine::Result<_>>()?;
                    rows.push(row);
                }
                json!({"head": {"vars": variables}, "results": {"bindings": rows}})
            }
            QueryResults::Boolean(value) => json!({"head": {}, "boolean": value}),
            QueryResults::Graph(_) => {
                return Err(Error::Invalid("SELECT or ASK query required".into()));
            }
        };
        Ok(result.to_string())
    })
    .map_err(error)
}

fn query_result_term(term: &Term) -> pyshacl_turbo_engine::Result<serde_json::Value> {
    use serde_json::json;
    Ok(match term {
        Term::NamedNode(value) => json!({"type": "uri", "value": value.as_str()}),
        Term::BlankNode(value) => json!({"type": "bnode", "value": value.as_str()}),
        // This RDF 1.1 result transport has no RDF 1.2 encoding (ADR 0086).
        Term::Literal(value) if value.direction().is_some() => {
            return Err(Error::Unsupported(
                "SHACL query results cannot carry RDF 1.2 directional literals".into(),
            ));
        }
        Term::Literal(value) => {
            let mut result = json!({"type": "literal", "value": value.value()});
            if let Some(language) = value.language() {
                result["xml:lang"] = json!(language);
            } else if value.has_explicit_datatype() {
                // The standard Oxigraph JSON writer omits xsd:string, losing
                // the explicit datatype required by RDFLib term identity.
                result["datatype"] = json!(value.datatype().as_str());
            }
            result
        }
        Term::Triple(_) => {
            return Err(Error::Unsupported(
                "SHACL query results cannot carry RDF 1.2 triple terms".into(),
            ));
        }
    })
}

#[pyclass(frozen, name = "CompiledShapes")]
pub struct PyCompiledShapes {
    inner: Arc<CompiledShapes>,
    conformance: turbo_conformance::Request,
}

impl PyCompiledShapes {
    /// Wrap a program compiled from this provider's actual retained source.
    pub fn from_program(program: CompiledShapes, conformance: turbo_conformance::Request) -> Self {
        Self {
            inner: Arc::new(program),
            conformance,
        }
    }

    /// Share this immutable program inside the same Python extension.
    pub fn shared_program(&self) -> Arc<CompiledShapes> {
        Arc::clone(&self.inner)
    }

    /// The immutable semantic policy selected before compilation.
    pub fn conformance_request(&self) -> &turbo_conformance::Request {
        &self.conformance
    }
}

/// Immutable data snapshot with a precomputed default-union view.
#[pyclass(frozen, name = "TargetData")]
struct PyTargetData {
    inner: Dataset,
    conformance: turbo_conformance::Request,
}

#[pymethods]
impl PyTargetData {
    #[new]
    #[pyo3(signature = (source, rdf_format, base, *, conformance="current"))]
    fn new(
        py: Python<'_>,
        source: &Bound<'_, PyAny>,
        rdf_format: &str,
        base: Option<&str>,
        conformance: &str,
    ) -> PyResult<Self> {
        let conformance = conformance::resolve(conformance)?;
        let input = terms::Input::read(source, rdf_format, base)?;
        py.detach(|| {
            let mut data = input.parse()?;
            let default: Vec<_> = data
                .iter()
                .filter(|quad| !quad.graph_name.is_default_graph())
                .map(|quad| {
                    Quad::new(
                        quad.subject,
                        quad.predicate,
                        quad.object,
                        GraphName::DefaultGraph,
                    )
                })
                .collect();
            data.extend(default);
            Ok(Self {
                inner: data,
                conformance,
            })
        })
        .map_err(error)
    }

    #[getter]
    fn conformance_request(&self) -> &str {
        self.conformance.original()
    }

    fn require_conformance(&self, conformance: &str) -> PyResult<()> {
        conformance::require(&self.conformance, conformance)
    }
}

type ReportOutput = (bool, Py<PyAny>, String, Option<Py<PyAny>>, Vec<String>);

#[pymethods]
impl PyCompiledShapes {
    #[staticmethod]
    #[pyo3(signature = (source, advanced, numeric_booleans, namespaces, *, _policy, conditional_shapes=false, conformance="current", use_shapes=Vec::new()))]
    #[allow(clippy::too_many_arguments)]
    fn from_input(
        py: Python<'_>,
        source: &canonical::ShapesInput,
        advanced: bool,
        numeric_booleans: bool,
        namespaces: Vec<(String, String)>,
        _policy: Py<NativeRegexPolicy>,
        conditional_shapes: bool,
        conformance: &str,
        use_shapes: Vec<Selected>,
    ) -> PyResult<Self> {
        let conformance = conformance::resolve(conformance)?;
        let policy = compilation_policy(py, _policy)?;
        let result = py.detach(|| {
            Ok(Self {
                conformance,
                inner: Arc::new(CompiledShapes::compile_options_with_host_policy(
                    source.source()?,
                    CompileOptions {
                        advanced,
                        numeric_booleans,
                        conditional_shapes,
                        use_shapes: selected_terms(use_shapes)?,
                    },
                    &namespaces,
                    python_decimal_digit,
                    policy.scalar(),
                    policy.resolver(),
                )?),
            })
        });
        let shapes: Self = policy.finish(result)?;
        log_shape_warnings(py, &shapes.inner);
        Ok(shapes)
    }

    #[new]
    #[pyo3(signature = (source, rdf_format, base, advanced, numeric_booleans, namespaces, *, _policy, conditional_shapes=false, conformance="current", use_shapes=Vec::new()))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        source: &str,
        rdf_format: &str,
        base: Option<&str>,
        advanced: bool,
        numeric_booleans: bool,
        namespaces: Vec<(String, String)>,
        _policy: Bound<'_, NativeRegexPolicy>,
        conditional_shapes: bool,
        conformance: &str,
        use_shapes: Vec<Selected>,
    ) -> PyResult<Self> {
        let conformance = conformance::resolve(conformance)?;
        let py = _policy.py();
        let policy = compilation_policy(py, _policy.unbind())?;
        let rdf_format = InputFormat::named(rdf_format)?;
        let result = py.detach(|| {
            let graph = pyshacl_turbo_engine::IndexedShapesSource::parse_graph(
                source,
                rdf_format.rdf,
                base,
            )?;
            Ok(Self {
                conformance,
                inner: Arc::new(CompiledShapes::compile_options_with_host_policy(
                    graph,
                    CompileOptions {
                        advanced,
                        numeric_booleans,
                        conditional_shapes,
                        use_shapes: selected_terms(use_shapes)?,
                    },
                    &namespaces,
                    python_decimal_digit,
                    policy.scalar(),
                    policy.resolver(),
                )?),
            })
        });
        let shapes: Self = policy.finish(result)?;
        log_shape_warnings(py, &shapes.inner);
        Ok(shapes)
    }

    /// This program limited to `use_shapes`, compiled from its retained source.
    #[pyo3(signature = (use_shapes, *, _policy))]
    fn select(
        &self,
        py: Python<'_>,
        use_shapes: Vec<Selected>,
        _policy: Py<NativeRegexPolicy>,
    ) -> PyResult<Self> {
        let policy = compilation_policy(py, _policy)?;
        let result = py.detach(|| {
            Ok(Self {
                conformance: self.conformance.clone(),
                inner: Arc::new(self.inner.select(
                    selected_terms(use_shapes)?,
                    python_decimal_digit,
                    policy.scalar(),
                    policy.resolver(),
                )?),
            })
        });
        policy.finish(result)
    }

    fn shape_nodes(&self) -> Vec<String> {
        self.inner.shape_nodes().map(ToString::to_string).collect()
    }

    #[getter(conformance_request)]
    fn selected_conformance_request(&self) -> &str {
        self.conformance.original()
    }

    fn require_conformance(&self, conformance: &str) -> PyResult<()> {
        conformance::require(&self.conformance, conformance)
    }

    fn targeting_index(
        &self,
        py: Python<'_>,
        data: &PyTargetData,
        skip: Vec<String>,
    ) -> PyResult<String> {
        conformance::require_match(&self.conformance, &data.conformance)?;
        py.detach(|| {
            let skip: std::collections::HashSet<_> = skip.into_iter().collect();
            let skipped = self
                .inner
                .shape_nodes()
                .filter(|node| skip.contains(&node.to_string()))
                .cloned()
                .collect();
            let index = self.inner.targeting_index(&data.inner, &skipped)?;
            let mut output = Dataset::new();
            for (focus, shapes) in index {
                for shape in shapes {
                    let subject = match shape {
                        Term::NamedNode(node) => NamedOrBlankNode::from(node),
                        Term::BlankNode(node) => NamedOrBlankNode::from(node),
                        _ => {
                            return Err(Error::Invalid(
                                "Shape identifier must be an IRI or blank node".into(),
                            ));
                        }
                    };
                    output.insert(&Quad::new(
                        subject,
                        NamedNode::new_unchecked("urn:pyshacl-turbo:target"),
                        focus.clone(),
                        GraphName::DefaultGraph,
                    ));
                }
            }
            serialize_graph(&output)
        })
        .map_err(error)
    }

    fn focus_nodes(
        &self,
        py: Python<'_>,
        node: &str,
        data: &PyTargetData,
        advanced: bool,
    ) -> PyResult<String> {
        conformance::require_match(&self.conformance, &data.conformance)?;
        py.detach(|| {
            let nodes = self.inner.shape_focus_nodes(node, &data.inner, advanced)?;
            let mut output = Dataset::new();
            for node in nodes {
                output.insert(&Quad::new(
                    NamedNode::new_unchecked("urn:pyshacl-turbo:inspection"),
                    NamedNode::new_unchecked("urn:pyshacl-turbo:focus"),
                    node,
                    GraphName::DefaultGraph,
                ));
            }
            serialize_graph(&output)
        })
        .map_err(error)
    }

    /// Whether validation needs an extension host (SHACL-JS, unresolved
    /// functions or target types).
    #[getter]
    fn uses_extensions(&self) -> bool {
        self.inner.uses_extensions()
    }

    #[getter]
    fn selected_frames_only(&self) -> bool {
        self.inner.uses_selected_frames_only()
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (source, rdf_format, base, iterate_rules, max_rule_iterations, max_validation_depth, include_data, allow_infos, allow_warnings, abort_on_first, focus_nodes, use_shapes, namespaces, *, _comparison_policy, extensions=None))]
    fn validate(
        &self,
        py: Python<'_>,
        source: &Bound<'_, PyAny>,
        rdf_format: &str,
        base: Option<&str>,
        iterate_rules: bool,
        max_rule_iterations: usize,
        max_validation_depth: usize,
        include_data: bool,
        allow_infos: bool,
        allow_warnings: bool,
        abort_on_first: bool,
        focus_nodes: Vec<Selected>,
        use_shapes: Vec<Selected>,
        namespaces: Vec<(String, String)>,
        _comparison_policy: Py<NativeValueComparisonPolicy>,
        extensions: Option<Py<PyAny>>,
    ) -> PyResult<ReportOutput> {
        let extensions = extension_host::PythonExtensions::new(extensions);
        let direct = rdf_format == "terms";
        let input = terms::Input::read(source, rdf_format, base)?;
        if let terms::Input::Boolean(data, source) = input {
            if data.is_none() && !self.inner.uses_selected_frames_only() {
                return Err(pyo3::exceptions::PyValueError::new_err(
                    "Program requires indexed DATA validation",
                ));
            }
            let comparison = boolean_validation::Comparison::capture(
                py,
                _comparison_policy,
                data.is_none()
                    || source.bind(py).get().requires_source_authority(
                        self.inner.requires_selected_focus(),
                        abort_on_first,
                    ),
            )?;
            let authority = comparison.authority();
            let options = (|| -> pyshacl_turbo_engine::Result<Options> {
                Ok(Options {
                    iterate_rules,
                    max_rule_iterations,
                    max_validation_depth,
                    allow_infos,
                    allow_warnings,
                    abort_on_first,
                    namespaces,
                    comparison: authority,
                    focus_nodes: selected_terms(focus_nodes)?,
                    use_shapes: selected_terms(use_shapes)?,
                    extensions: extensions.as_ref().map(|e| e.handle()),
                })
            })();
            let result = self.validate_boolean(py, data, source, options, include_data, comparison);
            return match (result, &extensions) {
                (Err(error), Some(extensions)) => Err(extensions.python_error(py, error)),
                (result, _) => result,
            };
        }

        let comparison = capture_comparison(py, _comparison_policy)?;
        let authority = comparison.authority();

        let result = py.detach(|| {
            let mut data = input.parse()?;
            let report = self.inner.validate(
                &mut data,
                Options {
                    iterate_rules,
                    max_rule_iterations,
                    max_validation_depth,
                    allow_infos,
                    allow_warnings,
                    abort_on_first,
                    namespaces,
                    comparison: authority,
                    focus_nodes: selected_terms(focus_nodes)?,
                    use_shapes: selected_terms(use_shapes)?,
                    extensions: extensions.as_ref().map(|e| e.handle()),
                },
            )?;
            Ok((
                report.conforms,
                terms::Output::graph(&report.graph, direct)?,
                report.text,
                if include_data {
                    Some(terms::Output::graph(&data, direct)?)
                } else {
                    None
                },
                report.recursion_warnings,
            ))
        });
        let (conforms, report, text, expanded, warnings) = match (result, &extensions) {
            (Err(error), Some(extensions)) => {
                comparison.publisher.publish(py)?;
                return Err(extensions.error(error));
            }
            (result, _) => comparison.finish(py, result)?,
        };
        Ok((
            conforms,
            report.into_python(py)?,
            text,
            expanded.map(|value| value.into_python(py)).transpose()?,
            warnings,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (source, rdf_format, base, iterate_rules, max_rule_iterations, max_validation_depth, focus_nodes, use_shapes, additions_only, *, _comparison_policy, extensions=None))]
    fn expand(
        &self,
        py: Python<'_>,
        source: &Bound<'_, PyAny>,
        rdf_format: &str,
        base: Option<&str>,
        iterate_rules: bool,
        max_rule_iterations: usize,
        max_validation_depth: usize,
        focus_nodes: Vec<Selected>,
        use_shapes: Vec<Selected>,
        additions_only: bool,
        _comparison_policy: Py<NativeValueComparisonPolicy>,
        extensions: Option<Py<PyAny>>,
    ) -> PyResult<(Py<PyAny>, Vec<String>)> {
        let extensions = extension_host::PythonExtensions::new(extensions);
        let direct = rdf_format == "terms";
        let input = terms::Input::read(source, rdf_format, base)?;
        let comparison = capture_comparison(py, _comparison_policy)?;
        let authority = comparison.authority();
        let result = py.detach(|| {
            let mut data = input.parse()?;
            let options = Options {
                comparison: authority,
                iterate_rules,
                max_rule_iterations,
                max_validation_depth,
                focus_nodes: selected_terms(focus_nodes)?,
                use_shapes: selected_terms(use_shapes)?,
                extensions: extensions.as_ref().map(|e| e.handle()),
                ..Options::default()
            };
            if additions_only {
                let delta = self.inner.expand_rules_delta(&mut data, options)?;
                Ok((
                    terms::Output::graph(&delta.graph, direct)?,
                    delta.recursion_warnings,
                ))
            } else {
                let warnings = self.inner.expand_rules(&mut data, options)?;
                Ok((terms::Output::graph(&data, direct)?, warnings))
            }
        });
        let (output, warnings) = match (result, &extensions) {
            (Err(error), Some(extensions)) => {
                comparison.publisher.publish(py)?;
                return Err(extensions.error(error));
            }
            (result, _) => comparison.finish(py, result)?,
        };
        Ok((output.into_python(py)?, warnings))
    }
}

/// Register SHACL capabilities in the dataset-owning extension.
///
/// Both binding surfaces borrow the provider's engine. Rust allocations never
/// cross independently loaded extensions.
pub fn register(
    module: &Bound<'_, PyModule>,
    regex_policy: Arc<RegexPolicy>,
    comparison_host: Arc<dyn ComparisonHost>,
) -> PyResult<()> {
    host_unicode::validate(module.py())?;
    if module.hasattr("_REGEX_POLICY")? {
        return Err(PyRuntimeError::new_err(
            "SHACL module is already registered",
        ));
    }
    regex_policy::install(module, regex_policy)?;
    comparison::install(module, comparison_host)?;
    module.add("SHAPES_BATCH_SIZE", canonical::BATCH_SIZE)?;
    module.add(
        "SHACL_ENGINE_FINGERPRINT",
        pyshacl_turbo_engine::engine_fingerprint(),
    )?;
    module.add_class::<PyCompiledShapes>()?;
    module.add_class::<boolean_input::BooleanInput>()?;
    module.add(
        "_INPUT_COPIES",
        boolean_input::kept::InputCopies::installed(module.py())?,
    )?;
    module.add_class::<selected_report::SelectedReport>()?;
    module.add(
        "SelectedSourceInterruption",
        module
            .py()
            .get_type::<boolean_input::caller::SelectedSourceInterruption>(),
    )?;
    module.add_class::<PyTargetData>()?;
    module.add_function(wrap_pyfunction!(parse_rdf, module)?)?;
    module.add_class::<canonical::ShapesInput>()?;
    module.add_function(wrap_pyfunction!(additions, module)?)?;
    module.add_function(wrap_pyfunction!(inoculate, module)?)?;
    module.add_function(wrap_pyfunction!(query, module)?)?;
    module.add(
        "ConstraintLoadFailure",
        module.py().get_type::<ConstraintLoadFailure>(),
    )?;
    module.add(
        "ShapeLoadFailure",
        module.py().get_type::<ShapeLoadFailure>(),
    )?;
    module.add(
        "ValidationFailure",
        module.py().get_type::<ValidationFailure>(),
    )?;
    module.add(
        "MalformedDeclaration",
        module.py().get_type::<MalformedDeclaration>(),
    )?;
    module.add("MalformedShape", module.py().get_type::<MalformedShape>())?;
    module.add(
        "MalformedConstraint",
        module.py().get_type::<MalformedConstraint>(),
    )?;
    module.add("MalformedRule", module.py().get_type::<MalformedRule>())?;
    module.add("UnknownRuleType", module.py().get_type::<UnknownRuleType>())?;
    module.add(
        "ReportableRuntimeFailure",
        module.py().get_type::<ReportableRuntimeFailure>(),
    )?;
    Ok(())
}
