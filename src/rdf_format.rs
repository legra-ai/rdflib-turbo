//! RDF syntax names accepted at the Python boundary.
use pyo3::exceptions::PyNotImplementedError;
use pyo3::prelude::*;
use turbo_rdf_io::{RdfSyntax, UnknownSyntax};

pub(crate) fn format(name: &str) -> PyResult<RdfSyntax> {
    name.parse()
        .map_err(|error: UnknownSyntax| PyNotImplementedError::new_err(error.to_string()))
}
