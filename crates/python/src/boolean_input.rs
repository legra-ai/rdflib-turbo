//! One ordinary-input owner and sparse source assessment, never a Python term mirror.
use pyo3::class::gc::{PyTraverseError, PyVisit};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyType};
use std::sync::Arc;
mod assessment;
mod borrowed;
pub(super) mod caller;
pub(crate) mod copy;
mod focus;
mod focus_acquire;
mod frame;
pub(super) mod kept;
pub(super) mod live;
mod memory;
mod order;
pub(super) mod selection;
mod sequence;
mod source;
mod subject;
const WINDOW: usize = 128;

/// Actual source acquisition authority, independent of its raw quad format.
#[derive(Clone, Copy, Debug)]
pub(super) enum Acquisition {
    GraphObjects,
    PreparedDatasetObjects,
    LegacyUnion,
}

/// Call-local ordinary source with one immutable native copy of its rows.
#[pyclass(frozen)]
pub(crate) struct BooleanInput {
    pub data: Option<Arc<copy::InputCopy>>,
    graph: Py<PyAny>,
    view: Option<Py<PyAny>>,
    classes: [Py<PyType>; 3],
    acquisition: Acquisition,
    pub(super) canonical_booleans: bool,
    /// Exact Graph, Memory store and terms: no user code observes source reads.
    pub(super) exact: bool,
}
impl BooleanInput {
    /// Whether validation must observe the live source rather than its copy.
    ///
    /// Boolean words keep their occurrence-specific owners. Class-targeted
    /// focus acquisition reads the copy only when no user code can observe
    /// the reads, and `abort_on_first` keeps the source's own focus order.
    pub(crate) fn requires_source_authority(
        &self,
        selected_focus: bool,
        abort_on_first: bool,
    ) -> bool {
        self.canonical_booleans || (selected_focus && (!self.exact || abort_on_first))
    }
}
#[pymethods]
impl BooleanInput {
    fn __traverse__(&self, visit: PyVisit<'_>) -> std::result::Result<(), PyTraverseError> {
        visit.call(&self.graph)?;
        if let Some(view) = &self.view {
            visit.call(view)?;
        }
        for class in &self.classes {
            visit.call(class)?;
        }
        Ok(())
    }
    #[new]
    #[pyo3(signature=(graph,nodes,flatten=false,*,_terms,_dataset,_view=None))]
    fn new(
        py: Python<'_>,
        graph: Py<PyAny>,
        nodes: &Bound<'_, PyDict>,
        flatten: bool,
        _terms: [Py<PyType>; 3],
        _dataset: Option<Py<PyType>>,
        _view: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let source = graph.bind(py);
        let context_aware = source.getattr("context_aware")?.is_truthy()?;
        let acquisition = if let Some(dataset) = _dataset {
            if !source.get_type().is_subclass(dataset.bind(py))? {
                return Err(pyo3::exceptions::PyTypeError::new_err(
                    "Prepared Dataset acquisition requires an actual Dataset instance",
                ));
            }
            Acquisition::PreparedDatasetObjects
        } else if context_aware {
            Acquisition::LegacyUnion
        } else {
            Acquisition::GraphObjects
        };
        if let Some(view) = _view {
            if !matches!(acquisition, Acquisition::GraphObjects) || flatten {
                return Err(pyo3::exceptions::PyValueError::new_err(
                    "Borrowed DATA requires an ordinary non-context Graph",
                ));
            }
            source::Factories::new(py, &_terms)?;
            if !view.bind(py).getattr("impl")?.is(source)
                || view.bind(py).call_method0("is_multigraph")?.is_truthy()?
            {
                return Err(pyo3::exceptions::PyValueError::new_err(
                    "Borrowed source view must select the same ordinary Graph",
                ));
            }
            return Ok(Self {
                data: None,
                graph,
                view: Some(view),
                classes: _terms,
                acquisition,
                canonical_booleans: false,
                exact: false,
            });
        }
        let (default, context_graph_class) = if context_aware {
            let rdflib = py.import("rdflib")?;
            // Dataset and its legacy base expose distinct default-graph APIs.
            // Select by the actual type, never by swallowing a getter failure.
            let attribute = if source.is_instance(&rdflib.getattr("ConjunctiveGraph")?)?
                && !source.is_instance(&rdflib.getattr("Dataset")?)?
            {
                "default_context"
            } else {
                "default_graph"
            };
            (
                Some(source.getattr(attribute)?.getattr("identifier")?),
                Some(rdflib.getattr("Graph")?),
            )
        } else {
            (None, None)
        };
        let context = if context_aware {
            None
        } else {
            memory::exact_context(source, &_terms)?
        };
        let copies = context
            .as_ref()
            .map(|_| kept::InputCopies::installed(py))
            .transpose()?;
        if let (Some(context), Some(copies)) = (&context, &copies)
            && let Some(live) = &context.live
            && let Some(copy) = copies.get().reuse(&context.store, &context.key, live)
        {
            copy.replay(nodes)?;
            return Ok(Self {
                data: Some(copy.data.clone()),
                graph,
                view: None,
                classes: _terms,
                acquisition,
                canonical_booleans: copy.canonical_booleans,
                exact: true,
            });
        }
        let memory = context
            .as_ref()
            .map(memory::ExactContext::rows)
            .transpose()?;
        let mut exact = memory.is_some();
        let mut rows: Box<dyn Iterator<Item = PyResult<Bound<'_, PyAny>>>> =
            if let (Some(rows), Some(context)) = (&memory, &context) {
                let rows = order::SubjectOrder::arrange(rows, &context.subjects, &_terms)?;
                Box::new(rows.into_iter().map(Ok))
            } else if context_aware {
                Box::new(source.call_method0("quads")?.try_iter()?)
            } else {
                Box::new(source.try_iter()?)
            };
        let factories = source::Factories::new(py, &_terms)?;
        let builder = copy::InputCopyBuilder::new().map_err(super::error)?;
        let mut transaction = builder.transaction().map_err(super::error)?;
        let mut canonical_booleans = false;
        let mut reader = exact.then(|| memory::ExactRows::new(py, &_terms, nodes));
        let mut identities = kept::Identities::default();
        loop {
            // bounded: one transfer window contains at most WINDOW RDF rows.
            let mut batch = Vec::with_capacity(WINDOW);
            while batch.len() < WINDOW {
                let Some(row) = rows.next() else { break };
                let row = row?;
                if let Some(staged) = reader.as_mut().map(|r| r.row(&row)).transpose()?.flatten() {
                    identities.insert(row.as_ptr() as usize);
                    batch.push(staged);
                    continue;
                }
                // A foreign term: the remaining rows use the checked generic path.
                reader = None;
                exact = false;
                batch.push(factories.quad(
                    &row,
                    Some(nodes),
                    context_aware,
                    default.as_ref(),
                    context_graph_class.as_ref(),
                    flatten,
                )?);
            }
            if batch.is_empty() {
                break;
            }
            py.detach(|| {
                for row in batch {
                    // Candidate proof is RDF word/datatype presence, including opaque caches.
                    canonical_booleans |= row.boolean;
                    transaction.insert(row.quad.as_ref());
                }
            });
        }
        py.detach(move || transaction.commit()).map_err(|error| {
            super::error(pyshacl_turbo_engine::Error::Runtime(error.to_string()))
        })?;
        let data = Arc::new(builder.finish());
        if let (Some(context), Some(copies)) = (&context, &copies) {
            match memory {
                Some(rows) if exact && context.live.is_some() => copies.get().keep(
                    &context.store,
                    &context.key,
                    kept::KeptCopy::new(rows, identities, data.clone(), canonical_booleans, nodes)?,
                )?,
                _ => copies.get().built(Some((&context.store, &context.key))),
            }
        }
        Ok(Self {
            data: Some(data),
            graph,
            view: None,
            classes: _terms,
            acquisition,
            canonical_booleans,
            exact,
        })
    }
}

#[cfg(test)]
mod tests;
