//! Serialized and JSON views of an exact-term dataset.
use oxigraph::model::*;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use turbo_rdf_io::{DocumentWriter, RdfSyntax};

pub(crate) fn serialize(data: &GeneralizedDataset, format: RdfSyntax) -> PyResult<String> {
    let mut writer = DocumentWriter::new(format);
    for quad in data.iter() {
        let quad =
            QuadRef::try_from(quad).map_err(|error| PyValueError::new_err(error.to_string()))?;
        writer
            .write(quad)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
    }
    writer
        .finish()
        .map_err(|e| PyRuntimeError::new_err(e.to_string()))
}
