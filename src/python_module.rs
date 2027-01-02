//! The `_native` Python extension module.
use pyo3::exceptions::{PyOSError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::IntoPyDict;
use turbo_rdf_io::{DocumentParser, ParseError, RdfSyntax};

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
    first_uses().map_err(PyRuntimeError::new_err)?;
    other_random_numbers_in_a_child(module)
}

/// A forked child has a copy of the generator of the thread that forked. Without a new seed, it
/// makes the same blank nodes, `UUID()` and `RAND()` as its parent and the other children.
///
/// Python calls this in the child, in that one thread. Threads that start later have a generator
/// of their own.
fn other_random_numbers_in_a_child(module: &Bound<'_, PyModule>) -> PyResult<()> {
    // Windows has no fork.
    if let Some(register) = module.py().import("os")?.getattr_opt("register_at_fork")? {
        let renew = wrap_pyfunction!(new_random_numbers, module)?;
        register.call(
            (),
            Some(&[("after_in_child", renew)].into_py_dict(module.py())?),
        )?;
    }
    Ok(())
}

#[pyfunction]
fn new_random_numbers() -> PyResult<()> {
    // The vendored query engine and the document codecs use distinct generators.
    oxigraph_rand::rng()
        .reseed()
        .map_err(|failed| PyOSError::new_err(failed.to_string()))?;
    rand::rng()
        .reseed()
        .map_err(|failed| PyOSError::new_err(failed.to_string()))
}

/// Make what is made once per process, under a lock.
///
/// A child that another thread forks in that moment would wait for it forever.
fn first_uses() -> Result<(), String> {
    // From here on, a forked child knows that it is one. What follows is made after that.
    turbo_forks::watch().map_err(|failed| failed.to_string())?;
    // The first store asks the system for the number of processors.
    oxigraph::store::Store::new().map_err(|failed| failed.to_string())?;
    // The readers of these two syntaxes each have a table of names.
    for syntax in [RdfSyntax::Turtle, RdfSyntax::N3] {
        DocumentParser::new(syntax)
            .parse("", |_| Ok::<_, ParseError>(()))
            .map_err(|failed| failed.to_string())?;
    }
    Ok(())
}
