//! The `_native` Python extension module.
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;

use crate::{NativeDataset, inference, regex_policy, shacl, store};

#[pymodule]
pub(crate) fn _native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let standalone_shacl = PyModule::new(module.py(), "shacl")?;
    shacl_bindings::register(
        &standalone_shacl,
        regex_policy::build(module.py())?,
        std::sync::Arc::new(inference::ComparisonHost::new(module.py())?),
    )?;
    shacl::register_standalone(&standalone_shacl)?;
    module.add_submodule(&standalone_shacl)?;
    module.add_class::<NativeDataset>()?;
    crate::conformance::register(module)?;
    module.add(
        "CanonicalizationBudgetExceeded",
        module
            .py()
            .get_type::<crate::canonical::CanonicalizationBudgetExceeded>(),
    )?;
    crate::rdf12::register(module)?;
    crate::n3_formulas::register(module)?;
    module.add_class::<inference::InferenceOutcome>()?;
    shacl::register(module)?;
    store::register(module)?;
    // The first store asks the system for the number of processors, under a lock that is taken
    // once. A child that another thread forks in that moment would wait for it forever.
    oxigraph::store::Store::new()
        .map(drop)
        .map_err(|failed| PyRuntimeError::new_err(failed.to_string()))
}
