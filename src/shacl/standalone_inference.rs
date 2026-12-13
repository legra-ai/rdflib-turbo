//! pySHACL `inference=` over caller-supplied RDF text, on the provider reasoner.
//!
//! ADR 0079 slice 3: the standalone SHACL surface no longer carries a reasoner of
//! its own. Text input reaches the same `crate::inference` closure that
//! owlrl-turbo and shared validation use, with pySHACL's pre-inference options.
use oxigraph::io::{RdfFormat, RdfSerializer};
use oxigraph::model::{Dataset, GeneralizedDataset, GraphName, NamedNode, QuadRef};
use pyo3::exceptions::{PyNotImplementedError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use shacl_bindings::InputFormat;

use super::settings::Mode;
use crate::inference::{self, InferenceOptions, InferenceRequest};
use crate::{Error, Result};

/// One validated standalone inference request, resolved on the caller thread.
struct StandaloneInference {
    format: InputFormat,
    mode: Mode,
    destination: Option<NamedNode>,
}

impl StandaloneInference {
    fn try_new(rdf_format: &str, mode: &str, destination: Option<&str>) -> PyResult<Self> {
        let format = InputFormat::named(rdf_format)?;
        let mode = Self::mode(mode)?;
        let destination = destination
            .map(NamedNode::new)
            .transpose()
            .map_err(|error| PyValueError::new_err(error.to_string()))?;
        Ok(Self {
            format,
            mode,
            destination,
        })
    }

    /// pySHACL's `inference=` names; `none` and the empty name keep the input.
    fn mode(name: &str) -> PyResult<Mode> {
        match name {
            "none" | "" => Ok(Mode::None),
            "rdfs" => Ok(Mode::Rdfs),
            "owlrl" => Ok(Mode::Owlrl),
            "both" => Ok(Mode::Both),
            _ => Err(PyNotImplementedError::new_err(format!(
                "Unsupported feature: inference: {name}"
            ))),
        }
    }

    /// Parse, close and serialize as N-Quads; the input is never partially closed.
    fn run(self, source: &str, request: InferenceRequest) -> Result<GeneralizedDataset> {
        let mut data = GeneralizedDataset::from(self.parse(source)?);
        if matches!(self.mode, Mode::None) {
            return Ok(data);
        }
        let mode = self.mode.name();
        match self.destination {
            Some(destination) => {
                inference::expand_into(&mut data, mode, GraphName::from(destination), request)?
            }
            None => inference::expand(&mut data, mode, request)?,
        };
        Ok(data)
    }

    fn parse(&self, source: &str) -> Result<Dataset> {
        self.format.parse(source, None).map_err(Error::from)
    }
}

/// A closed dataset as published to pySHACL: standard RDF only.
struct StandardRdfOutput(GeneralizedDataset);

impl StandardRdfOutput {
    /// N-Quads of every standard RDF statement.
    ///
    /// Generalized intermediates (literal subjects, non-IRI predicates) stay
    /// internal to the reasoner: pyshacl-turbo ADR 0021 keeps public inference
    /// output within standard RDF.
    fn nquads(&self) -> PyResult<String> {
        let mut writer = RdfSerializer::from_format(RdfFormat::NQuads).for_writer(Vec::new());
        for quad in self
            .0
            .iter()
            .filter_map(|quad| QuadRef::try_from(quad).ok())
        {
            writer
                .serialize_quad(quad)
                .map_err(|error| PyRuntimeError::new_err(error.to_string()))?;
        }
        let bytes = writer
            .finish()
            .map_err(|error| PyRuntimeError::new_err(error.to_string()))?;
        String::from_utf8(bytes).map_err(|error| PyRuntimeError::new_err(error.to_string()))
    }
}

/// Close `source` under pySHACL's `inference=` mode and return N-Quads.
///
/// With a destination, only new statements enter that graph and the original
/// contexts stay intact; without one, a multi-graph input gains the union's new
/// statements in the default graph.
#[pyfunction]
#[pyo3(signature = (source, rdf_format, mode, destination=None))]
pub(super) fn infer(
    py: Python<'_>,
    source: &str,
    rdf_format: &str,
    mode: &str,
    destination: Option<&str>,
) -> PyResult<String> {
    let standalone = StandaloneInference::try_new(rdf_format, mode, destination)?;
    let (request, publisher) =
        InferenceRequest::capture(py, None, InferenceOptions::pyshacl_pre_inference())?;
    let closed = publisher.complete(py, py.detach(|| standalone.run(source, request)))?;
    let output = StandardRdfOutput(closed);
    py.detach(|| output.nquads())
}
