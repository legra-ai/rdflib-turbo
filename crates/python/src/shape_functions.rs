//! Functions that a program registered with RDFLib, called by the SPARQL of its shapes.
use std::sync::Arc;

use pyo3::prelude::*;
use pyshacl_turbo_engine::oxigraph::model::NamedNode;
use pyshacl_turbo_engine::{CompiledShapes, FunctionHost, RegisteredFunctions};

/// Calls into Python for one evaluation.
pub trait PythonCalls: FunctionHost {
    /// The exception of a function that ended the evaluation, given once.
    fn raised(&self) -> Option<PyErr>;
}

/// The registered functions that one evaluation of shapes calls.
#[pyclass(frozen, module = "rdflib_turbo._native")]
pub struct ShapeFunctions {
    registered: RegisteredFunctions,
    calls: Arc<dyn PythonCalls>,
}

impl ShapeFunctions {
    /// Functions with these names, called through `calls`.
    pub fn new<C: PythonCalls + 'static>(names: Vec<NamedNode>, calls: Arc<C>) -> Self {
        let host: Arc<dyn FunctionHost> = calls.clone();
        Self {
            registered: RegisteredFunctions::new(names, host),
            calls,
        }
    }
}

/// The answer of RDFLib's table for one evaluation. Most shapes call no function of a program,
/// and then Python isn't asked.
#[derive(Default)]
pub struct FoundFunctions(Option<Py<ShapeFunctions>>);

impl FoundFunctions {
    /// Look up what these shapes call, in the table as it is now.
    pub fn find(py: Python<'_>, shapes: &CompiledShapes) -> PyResult<Self> {
        let called = shapes.called_functions();
        if called.is_empty() {
            return Ok(Self::default());
        }
        let names: Vec<_> = called
            .iter()
            .map(|name| (name.as_str(), shapes.declares_in_javascript(name)))
            .collect();
        let found = py
            .import("rdflib_turbo._functions")?
            .call_method1("called_in_shapes", (names,))?
            .extract()?;
        Ok(Self(found))
    }

    /// What the engine needs to call them.
    pub fn registered(&self) -> Option<RegisteredFunctions> {
        self.0.as_ref().map(|found| found.get().registered.clone())
    }

    /// The exception that a function raised, instead of the outcome that it left behind.
    pub fn raised(&self) -> PyResult<()> {
        let raised = self.0.as_ref().and_then(|found| found.get().calls.raised());
        raised.map_or(Ok(()), Err)
    }
}
