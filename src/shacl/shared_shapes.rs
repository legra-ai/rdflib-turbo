//! Compiled SHACL shapes shared by datasets, stores and transactions.
use std::sync::Arc;

use pyo3::prelude::*;
use pyshacl_turbo_engine::CompiledShapes;
use turbo_rdf_io::RdfSyntax;

use super::settings::Settings;
use super::{Inoculation, Output, Report, dataset_validation, error, expansion, settings};
use crate::NativeDataset;
use crate::store::{NativeStore, NativeTransaction};

#[pyclass(frozen)]
pub(crate) struct SharedShapes {
    pub(super) inner: Arc<CompiledShapes>,
    pub(super) comparison_host: Arc<dyn shacl_bindings::ComparisonHost>,
    pub(super) conformance: Arc<crate::conformance::Policy>,
}

impl SharedShapes {
    pub(super) fn require_dataset_policy(
        &self,
        py: Python<'_>,
        dataset: &NativeDataset,
    ) -> PyResult<()> {
        let policy = py
            .detach(|| {
                dataset
                    .inner
                    .read()
                    .map(|data| Arc::clone(&data.policy))
                    .map_err(|_| crate::Error::Runtime("Dataset lock poisoned".into()))
            })
            .map_err(crate::error)?;
        shacl_bindings::conformance::require_match(self.conformance.request(), policy.request())
    }
}

#[pymethods]
impl SharedShapes {
    #[staticmethod]
    #[pyo3(signature = (program, *, _comparison_policy))]
    pub(super) fn from_compiled(
        py: Python<'_>,
        program: &shacl_bindings::PyCompiledShapes,
        _comparison_policy: Py<shacl_bindings::NativeValueComparisonPolicy>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: program.shared_program(),
            conformance: Arc::new(crate::conformance::Policy::resolve(
                program.conformance_request().original(),
            )?),
            comparison_host: shacl_bindings::comparison_host(py, _comparison_policy)?,
        })
    }

    pub(super) fn shares_program(&self, program: &shacl_bindings::PyCompiledShapes) -> bool {
        Arc::ptr_eq(&self.inner, &program.shared_program())
    }

    #[getter]
    fn conformance(&self) -> crate::conformance::ConformanceInfo {
        self.conformance.info()
    }

    fn require_conformance(&self, conformance: &str) -> PyResult<()> {
        self.conformance.require(conformance)
    }

    #[new]
    #[pyo3(signature = (source, advanced, namespaces, numeric_booleans=true, *, _policy, _comparison_policy, conditional_shapes=false, conformance="current"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        py: Python<'_>,
        source: &str,
        advanced: bool,
        namespaces: Vec<(String, String)>,
        numeric_booleans: bool,
        _policy: Py<shacl_bindings::NativeRegexPolicy>,
        _comparison_policy: Py<shacl_bindings::NativeValueComparisonPolicy>,
        conditional_shapes: bool,
        conformance: &str,
    ) -> PyResult<Self> {
        let conformance = Arc::new(crate::conformance::Policy::resolve(conformance)?);
        let policy = shacl_bindings::compilation_policy(py, _policy)?;
        let comparison_host = shacl_bindings::comparison_host(py, _comparison_policy)?;
        let result = py.detach(|| {
            let graph = pyshacl_turbo_engine::IndexedShapesSource::parse_graph(
                source,
                RdfSyntax::Turtle,
                None,
            )?;
            Ok(Self {
                comparison_host,
                conformance,
                inner: Arc::new(CompiledShapes::compile_options_with_host_policy(
                    graph,
                    pyshacl_turbo_engine::CompileOptions {
                        advanced,
                        numeric_booleans,
                        conditional_shapes,
                        ..Default::default()
                    },
                    &namespaces,
                    shacl_bindings::python_decimal_digit,
                    policy.scalar(),
                    policy.resolver(),
                )?),
            })
        });
        let shapes: Self = policy.finish_with(result, error)?;
        shacl_bindings::log_ignored_constraints(py, &shapes.inner);
        Ok(shapes)
    }

    pub(crate) fn expand(
        &self,
        py: Python<'_>,
        dataset: &NativeDataset,
        settings: &str,
        inplace: bool,
    ) -> PyResult<expansion::Output> {
        self.expand_dataset(py, dataset, settings, inplace)
    }

    pub(crate) fn validate(
        &self,
        py: Python<'_>,
        dataset: &NativeDataset,
        settings: &str,
        inplace: bool,
    ) -> PyResult<Output> {
        self.validate_dataset(py, dataset, settings, inplace)
    }

    pub(super) fn prepare_dataset(
        &self,
        py: Python<'_>,
        dataset: Py<NativeDataset>,
        settings: &str,
        inplace: bool,
    ) -> PyResult<dataset_validation::PreparedDatasetValidation> {
        self.prepare_dataset_validation(py, dataset, settings, inplace)
    }

    #[pyo3(signature = (store, settings, inplace, graph=None, *, ontology=None))]
    fn validate_store(
        &self,
        py: Python<'_>,
        store: &NativeStore,
        settings: &str,
        inplace: bool,
        graph: Option<&str>,
        ontology: Option<PyRef<'_, Inoculation>>,
    ) -> PyResult<Output> {
        shacl_bindings::conformance::require_match(
            self.conformance.request(),
            store.policy().map_err(crate::error)?.request(),
        )?;
        let captured = Settings::capture(py, settings, self.comparison_host.as_ref())?;
        let graph = graph
            .map(crate::store::parse_graph_scope)
            .transpose()
            .map_err(crate::error)?;
        let ontology = ontology.map(|ontology| ontology.shared());
        let settings::Captured {
            options,
            inference,
            publisher,
        } = captured;
        if inplace {
            let result = py.detach(|| match inference {
                Some(inference) => store.prepare_inferred_validation(
                    self.inner.clone(),
                    options,
                    graph,
                    ontology,
                    inference,
                ),
                None => store.prepare_validation(self.inner.clone(), options, graph, ontology),
            });
            let mut prepared = settings::Captured::complete(publisher, py, result)?;
            let output = prepared.output()?;
            prepared.accept(py)?;
            return Ok(output);
        }
        if inference.is_some() || ontology.is_some() {
            return settings::Captured::complete(
                publisher,
                py,
                py.detach(|| {
                    store.validate_readonly(
                        &self.inner,
                        options,
                        graph,
                        ontology.as_deref(),
                        inference,
                    )
                }),
            )
            .map(Report::into_output);
        }
        settings::Captured::complete(
            publisher,
            py,
            py.detach(|| store.validate_shapes(self.inner.clone(), options, false, graph)),
        )
        .map(Report::into_output)
    }

    /// pySHACL `shacl_rules` on a transaction: inoculation, pre-inference, then rules.
    #[pyo3(signature = (transaction, settings, graph=None, *, ontology=None))]
    fn prepare_rules_transaction(
        &self,
        py: Python<'_>,
        transaction: &NativeTransaction,
        settings: &str,
        graph: Option<&str>,
        ontology: Option<PyRef<'_, Inoculation>>,
    ) -> PyResult<crate::store::PreparedRules> {
        let ontology = ontology.map(|ontology| ontology.shared());
        let parsed = shacl_bindings::conformance::require_match(
            self.conformance.request(),
            &transaction.conformance_request(),
        )
        .and_then(|_| Settings::capture(py, settings, self.comparison_host.as_ref()))
        .and_then(|captured| {
            graph
                .map(crate::store::parse_graph_scope)
                .transpose()
                .map(|graph| (captured, graph))
                .map_err(crate::error)
        });
        let (captured, graph) = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                py.detach(|| transaction.abort_validation())
                    .map_err(crate::error)?;
                return Err(error);
            }
        };
        let settings::Captured {
            options,
            inference,
            publisher,
        } = captured;
        settings::Captured::complete(
            publisher,
            py,
            py.detach(|| {
                transaction.prepare_rules(self.inner.clone(), options, graph, ontology, inference)
            }),
        )
    }

    #[pyo3(signature = (transaction, settings, inplace, graph=None, *, ontology=None))]
    fn prepare_transaction(
        &self,
        py: Python<'_>,
        transaction: &NativeTransaction,
        settings: &str,
        inplace: bool,
        graph: Option<&str>,
        ontology: Option<PyRef<'_, Inoculation>>,
    ) -> PyResult<crate::store::PreparedValidation> {
        let ontology = ontology.map(|ontology| ontology.shared());
        let parsed = shacl_bindings::conformance::require_match(
            self.conformance.request(),
            &transaction.conformance_request(),
        )
        .and_then(|_| Settings::capture(py, settings, self.comparison_host.as_ref()))
        .and_then(|captured| {
            graph
                .map(crate::store::parse_graph_scope)
                .transpose()
                .map(|graph| (captured, graph))
                .map_err(crate::error)
        });
        let (captured, graph) = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                py.detach(|| transaction.abort_validation())
                    .map_err(crate::error)?;
                return Err(error);
            }
        };
        let settings::Captured {
            options,
            inference,
            publisher,
        } = captured;
        let result = py.detach(|| match inference {
            Some(inference) => transaction.prepare_inferred_validation(
                self.inner.clone(),
                options,
                inplace,
                graph,
                ontology,
                inference,
            ),
            None => transaction.prepare_validation(
                self.inner.clone(),
                options,
                inplace,
                graph,
                ontology,
            ),
        });
        settings::Captured::complete(publisher, py, result)
    }

    fn validate_transaction(
        &self,
        py: Python<'_>,
        transaction: &NativeTransaction,
        settings: &str,
        inplace: bool,
    ) -> PyResult<Output> {
        let mut prepared =
            self.prepare_transaction(py, transaction, settings, inplace, None, None)?;
        let output = prepared.output()?;
        prepared.accept(py)?;
        Ok(output)
    }
}
