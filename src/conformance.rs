//! Native profile inspection; operation propagation is a separate integration.
use pyo3::exceptions::{PyNotImplementedError, PyValueError};
use pyo3::prelude::*;
use turbo_conformance::{REFERENCES, Request};

/// Resolved once, then shared immutably by an owner's derived handles.
#[derive(Debug, Default)]
pub(crate) struct Policy(Request);

impl Policy {
    pub(crate) fn resolve(source: &str) -> PyResult<Self> {
        let request =
            Request::parse(source).map_err(|error| PyValueError::new_err(error.to_string()))?;
        request
            .require_available()
            .map_err(|error| PyNotImplementedError::new_err(error.to_string()))?;
        Ok(Self(request))
    }

    pub(crate) fn info(&self) -> ConformanceInfo {
        ConformanceInfo::new(self.0.clone())
    }

    pub(crate) fn require(&self, source: &str) -> PyResult<()> {
        let selected = Self::resolve(source)?;
        if self.0 != selected.0 {
            return Err(PyValueError::new_err(
                "Conformance selection conflicts with the immutable owner policy",
            ));
        }
        Ok(())
    }
}

/// Immutable inspection snapshot. A declared target is not an activation proof.
#[pyclass(frozen, module = "rdflib_turbo._native")]
#[derive(Debug)]
pub(crate) struct ConformanceInfo {
    #[pyo3(get)]
    requested: String,
    #[pyo3(get)]
    canonical: String,
    #[pyo3(get)]
    kind: String,
    #[pyo3(get)]
    available: bool,
    #[pyo3(get)]
    unavailable_reason: Option<String>,
    #[pyo3(get)]
    policy_id: Option<String>,
    // bounded: at most nine selected modules, each from the static registry.
    #[pyo3(get)]
    specifications: Vec<(String, String, String)>,
    // bounded: the closed three-reference compatibility bundle.
    #[pyo3(get)]
    reference_versions: Vec<(String, String)>,
}

impl ConformanceInfo {
    fn new(request: Request) -> Self {
        let unavailable_reason = request.unavailable_reason().map(str::to_owned);
        let available = unavailable_reason.is_none();
        // This is a semantic policy component, not a replacement for existing
        // owner, engine-source, query, namespace or dataset-revision cache keys.
        let policy_id = available.then(|| format!(
            "turbo-conformance/1;provider={};exact-term-storage=true;persistence={};profile=current",
            env!("CARGO_PKG_VERSION"), cfg!(feature = "persistence"),
        ));
        Self {
            requested: request.original().to_owned(),
            canonical: request.canonical(),
            kind: request.kind().to_owned(),
            available,
            unavailable_reason,
            policy_id,
            specifications: request
                .specifications()
                .map(|spec| {
                    (
                        spec.module.to_owned(),
                        spec.level.to_owned(),
                        spec.document.to_owned(),
                    )
                })
                .collect(),
            reference_versions: if request.kind() == "compatibility" {
                REFERENCES
                    .iter()
                    .map(|(name, version)| (name.to_string(), version.to_string()))
                    .collect()
            } else {
                Vec::new()
            },
        }
    }
}

/// Inspect a request without activating an unavailable complete profile.
#[pyfunction]
#[pyo3(signature = (conformance="current"))]
fn inspect_conformance(conformance: &str) -> PyResult<ConformanceInfo> {
    let request =
        Request::parse(conformance).map_err(|error| PyValueError::new_err(error.to_string()))?;
    Ok(ConformanceInfo::new(request))
}

/// Resolve an available request; unsupported targets never fall back to current.
#[pyfunction]
#[pyo3(signature = (conformance="current"))]
fn resolve_conformance(conformance: &str) -> PyResult<ConformanceInfo> {
    Ok(Policy::resolve(conformance)?.info())
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<ConformanceInfo>()?;
    module.add_function(wrap_pyfunction!(inspect_conformance, module)?)?;
    module.add_function(wrap_pyfunction!(resolve_conformance, module)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_owners_copy_policy_and_abort_failed_transaction_selection() {
        Python::initialize();
        Python::attach(|py| {
            let module = pyo3::types::PyModule::new(py, "owner_policy_fixture").unwrap();
            module.add_class::<crate::NativeDataset>().unwrap();
            module.add_class::<crate::store::NativeStore>().unwrap();
            py.run(
                c"
source = ' current '
for owner in (NativeDataset(conformance=source), NativeStore(conformance=source)):
    assert owner.conformance.requested == source
    assert owner.conformance.canonical == 'current'
dataset = NativeDataset(conformance=source)
assert dataset.copy().conformance.requested == source
store = NativeStore(conformance=source)
assert store.fork_graph().conformance.requested == source
for invalid in ('rdf=1.1', 'latest', None):
    transaction = store.transaction()
    assert transaction.conformance.requested == source
    assert transaction.fork_graph().conformance.requested == source
    transaction.update('INSERT DATA { <urn:s> <urn:p> <urn:o> }')
    try:
        transaction.require_conformance(invalid)
    except (TypeError, ValueError, NotImplementedError):
        pass
    else:
        raise AssertionError('invalid or unavailable selection accepted')
    assert len(store) == 0
    try:
        len(transaction)
    except RuntimeError:
        pass
    else:
        raise AssertionError('failed transaction remained active')
",
                Some(&module.dict()),
                None,
            )
            .unwrap();
        });
    }

    #[test]
    fn native_profile_metadata_preserves_selection_and_refuses_activation() {
        Python::initialize();
        Python::attach(|py| {
            let current = resolve_conformance("current").unwrap();
            assert!(current.available);
            assert!(
                current
                    .policy_id
                    .unwrap()
                    .contains(env!("CARGO_PKG_VERSION"))
            );
            assert!(current.specifications.is_empty());
            assert!(current.reference_versions.is_empty());
            assert!(
                inspect_conformance("rdf=1.2")
                    .unwrap_err()
                    .is_instance_of::<PyValueError>(py)
            );
            let source = "rdf=1.1;rdfs=1.1";
            let standard = inspect_conformance(source).unwrap();
            assert!(!standard.available);
            assert_eq!(standard.specifications.len(), 2);
            assert!(standard.policy_id.is_none());
            assert!(
                resolve_conformance(source)
                    .unwrap_err()
                    .is_instance_of::<PyNotImplementedError>(py)
            );
        });
    }
}
