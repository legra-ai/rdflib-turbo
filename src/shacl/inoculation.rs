//! pySHACL ontology inoculation, staged over a borrowed source.
//!
//! pySHACL 0.40.2 copies the ontology's RDFS/OWL axioms and explicit
//! NamedIndividuals into the data graph before inference and validation
//! (`Validator.mix_in_ontology`). Here the copy is a private overlay over the
//! caller's store or transaction view (ADR 0079 transaction model): the data is
//! never cloned, and the staged rows reach storage only when an in-place
//! validation is accepted.
use std::sync::Arc;

use oxigraph::model::{Dataset, GeneralizedQuad, GraphName, NamedNode};
use pyo3::prelude::*;
use pyshacl_turbo_engine::GraphRead;
use turbo_rdf_io::RdfSyntax;

use crate::inference::BorrowedInference;
use crate::{Result, error};

/// pySHACL's destination for a multi-graph data source.
const INOCULATION_GRAPH: &str = "urn:pyshacl:inoculation";

/// A parsed ontology whose inoculation rows are staged per validation.
#[pyclass(frozen, module = "rdflib_turbo._native")]
pub(crate) struct Inoculation {
    ontology: Arc<Dataset>,
}

#[pymethods]
impl Inoculation {
    /// Parse a flattened N-Triples ontology document once, off the interpreter lock.
    #[new]
    fn new(py: Python<'_>, source: &str) -> PyResult<Self> {
        py.detach(|| {
            pyshacl_turbo_engine::parse_graph(source, RdfSyntax::NTriples, None)
                .map(|ontology| Self {
                    ontology: Arc::new(ontology),
                })
                .map_err(crate::Error::from)
        })
        .map_err(error)
    }
}

impl Inoculation {
    pub(crate) fn shared(&self) -> Arc<Dataset> {
        self.ontology.clone()
    }
}

/// The destination of inoculated rows for one validation scope.
pub(crate) struct InoculationScope;

impl InoculationScope {
    /// pySHACL inoculates a Graph itself and a Dataset's reserved named graph.
    pub(crate) fn destination(scoped: bool) -> GraphName {
        if scoped {
            GraphName::DefaultGraph
        } else {
            NamedNode::new_unchecked(INOCULATION_GRAPH).into()
        }
    }

    /// Stream the ontology's inoculated rows into a fresh private overlay of `source`.
    pub(crate) fn stage<'a, G: GraphRead + ?Sized>(
        source: &'a G,
        ontology: &Dataset,
        destination: GraphName,
    ) -> Result<BorrowedInference<'a, G>> {
        let mut overlay = BorrowedInference::new(source, destination);
        overlay.separate_graphs();
        let mut failure = None;
        pyshacl_turbo_engine::inoculate_into(ontology, |quad| {
            if failure.is_none()
                && let Err(cause) = overlay.stage(GeneralizedQuad::from(quad))
            {
                failure = Some(cause);
            }
        });
        failure.map_or(Ok(overlay), Err)
    }
}

#[cfg(test)]
#[path = "inoculation_tests.rs"]
mod tests;
