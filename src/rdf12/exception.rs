//! Typed Python exceptions for RDF 1.2 terms the boundary refuses.
use pyo3::create_exception;
use pyo3::exceptions::{PyNotImplementedError, PyValueError};
use pyo3::prelude::*;

create_exception!(
    rdflib_turbo._native,
    TripleTermNestingError,
    PyValueError,
    "An RDF 1.2 triple term nests deeper than MAX_TRIPLE_TERM_DEPTH (32)."
);

create_exception!(
    rdflib_turbo._native,
    UnrepresentableTermError,
    PyNotImplementedError,
    "An RDF 1.2 term reached an operation that cannot represent it without loss."
);

/// Adds the RDF 1.2 exceptions and the shared nesting limit to `_native`.
pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add(
        "TripleTermNestingError",
        py.get_type::<TripleTermNestingError>(),
    )?;
    module.add(
        "UnrepresentableTermError",
        py.get_type::<UnrepresentableTermError>(),
    )?;
    module.add(
        "MAX_TRIPLE_TERM_DEPTH",
        rdf_structural_model::MAX_TRIPLE_TERM_DEPTH.get(),
    )
}
