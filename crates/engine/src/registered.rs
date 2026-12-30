//! Functions for SPARQL that the host program registered, such as those of RDFLib.
//!
//! They are not extensions of a shapes graph: they get no data graph, a node expression
//! cannot name them, and a program that has some still validates and infers natively. The
//! caller looks up [`called_functions`](crate::CompiledShapes::called_functions) for each
//! evaluation, so compiled shapes keep nothing about a registration.
use std::sync::Arc;

use oxigraph::model::{NamedNode, Term};

use crate::Result;

/// Calls the functions that a host program registered.
pub trait FunctionHost: Send + Sync {
    /// The value of a call. `None` is an error in the expression, as SPARQL defines it. An
    /// `Err` stops the evaluation, which then fails too. The host keeps its own error.
    fn call(&self, name: &NamedNode, arguments: &[Term]) -> Result<Option<Term>>;
}

/// The registered functions that the SPARQL of one shapes graph calls.
#[derive(Clone)]
pub struct RegisteredFunctions {
    // bounded: at most one name for each function in the text of the shapes.
    names: Arc<[NamedNode]>,
    host: Arc<dyn FunctionHost>,
}

impl RegisteredFunctions {
    /// Functions with these names, called through `host`.
    pub fn new(names: impl IntoIterator<Item = NamedNode>, host: Arc<dyn FunctionHost>) -> Self {
        Self {
            names: names.into_iter().collect(),
            host,
        }
    }

    /// The same functions, called through another host.
    #[must_use]
    pub fn through(&self, host: Arc<dyn FunctionHost>) -> Self {
        Self {
            names: Arc::clone(&self.names),
            host,
        }
    }

    /// Call one of the functions.
    pub fn call(&self, name: &NamedNode, arguments: &[Term]) -> Result<Option<Term>> {
        self.host.call(name, arguments)
    }

    pub(crate) fn names(&self) -> &[NamedNode] {
        &self.names
    }
}

impl std::fmt::Debug for RegisteredFunctions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("RegisteredFunctions")
            .field(&self.names)
            .finish()
    }
}
