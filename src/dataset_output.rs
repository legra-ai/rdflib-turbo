//! Serialized and JSON views of an exact-term dataset.
use oxigraph::io::{RdfFormat, RdfSerializer};
use oxigraph::model::*;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;

pub(crate) fn serialize(data: &GeneralizedDataset, format: RdfFormat) -> PyResult<String> {
    let mut writer = RdfSerializer::from_format(format).for_writer(Vec::new());
    for quad in data.iter() {
        let quad =
            QuadRef::try_from(quad).map_err(|error| PyValueError::new_err(error.to_string()))?;
        writer
            .serialize_quad(quad)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
    }
    String::from_utf8(
        writer
            .finish()
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?,
    )
    .map_err(|e| PyRuntimeError::new_err(e.to_string()))
}
