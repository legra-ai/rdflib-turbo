//! Internal exact-term adapter. No production caller is switched by this crate.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod literal;
mod owned;
mod quad;
#[cfg(feature = "rdf-12")]
mod triple;

use iri_rfc3987::Iri;
use oxrdf::TermRef;
pub use quad::{ModelQuad, QuadView};
use rdf_structural_model::{BlankNodeId, GeneralizedTerm, ModelError, TermView};
#[cfg(feature = "rdf-12")]
pub use triple::Nested;

/// RDFLib's distinction between a simple string and explicit `xsd:string`.
/// This profile extension preserves presentation identity beyond standard RDF.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExactExtension<Text> {
    /// A simple string without an explicit datatype.
    SimpleString(Text),
}

/// Owned shared-model term using the exact-storage profile.
pub type ModelTerm = GeneralizedTerm<String, ExactExtension<String>>;
/// Borrowed shared-model term with an opaque native nested-triple handle.
pub type View<'a> = TermView<'a, Nested<'a>, ExactExtension<&'a str>>;

/// Uninhabited nested handle when this adapter is built without RDF 1.2.
#[cfg(not(feature = "rdf-12"))]
#[derive(Debug)]
pub enum Nested<'a> {
    /// No native triple term can be produced by this feature configuration.
    Impossible(std::convert::Infallible, std::marker::PhantomData<&'a ()>),
}

/// Explicit representability and resource-limit failures.
#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    /// A native IRI is not a checked absolute IRI.
    #[error("native term contains an invalid absolute IRI")]
    InvalidIri,
    /// Metadata is outside the shared checked RDF domain.
    #[error(transparent)]
    InvalidModel(#[from] ModelError),
    /// The selected blank-node scope differs from the incoming identity.
    #[error("blank node belongs to another scope")]
    ForeignBlankScope,
    /// The backend cannot encode the abstract blank label.
    #[error("blank label is not encodable by the backend")]
    InvalidBlankLabel,
    /// The feature build cannot encode this term kind.
    #[error("RDF 1.2 encoding is disabled")]
    Rdf12Disabled,
    /// Native nested triples require IRI/blank subjects and IRI predicates.
    #[error("generalized nested triple position is not encodable by the backend")]
    UnsupportedNestedPosition,
    /// Only default, IRI and blank graph names are encodable by this backend.
    #[error("generalized graph name is not encodable by the backend")]
    UnsupportedGraphName,
    /// Recursive traversal reached its explicit cap.
    #[error("triple term nesting exceeds the bridge limit")]
    DepthExceeded,
    /// One owned conversion exceeds its total copied-text budget.
    #[error("owned term text exceeds the bridge byte limit")]
    OwnedBytesExceeded,
    /// Invalid configured limits.
    #[error("bridge limits require depth 1..=128 and a nonzero owned byte limit")]
    InvalidLimits,
}

/// Per-term limits; no graph-sized identity map or cache is maintained.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    depth: usize,
    bytes: usize,
}

impl Limits {
    /// Require explicit finite budgets. The hard depth ceiling bounds stack use.
    pub fn new(depth: usize, bytes: usize) -> Result<Self, BridgeError> {
        if !(1..=128).contains(&depth) || bytes == 0 {
            return Err(BridgeError::InvalidLimits);
        }
        Ok(Self { depth, bytes })
    }
}

/// A lexical bridge bound to one caller-selected blank-node domain.
#[derive(Debug)]
pub struct TermBridge<'scope> {
    scope: Iri<&'scope str>,
    limits: Limits,
}

impl<'scope> TermBridge<'scope> {
    /// Select the checked blank scope and explicit per-conversion limits.
    pub const fn new(scope: Iri<&'scope str>, limits: Limits) -> Self {
        Self { scope, limits }
    }

    /// Project one term without allocating or recursively copying nested terms.
    /// Nested positions are checked when traversed, not eagerly materialized.
    pub fn view<'a>(&'a self, term: TermRef<'a>) -> Result<View<'a>, BridgeError> {
        self.project(term, 0)
    }

    fn project<'a>(&'a self, term: TermRef<'a>, _depth: usize) -> Result<View<'a>, BridgeError> {
        match term {
            TermRef::NamedNode(iri) => Ok(TermView::Iri(Self::iri(iri.as_str())?)),
            TermRef::BlankNode(blank) => Ok(TermView::BlankNode(BlankNodeId::try_new(
                Self::iri(self.scope.as_str())?,
                blank.as_str(),
            )?)),
            TermRef::Literal(literal) => self.literal_view(literal),
            #[cfg(feature = "rdf-12")]
            TermRef::Triple(triple) => {
                self.check_depth(_depth + 1)?;
                Ok(TermView::Triple(Nested::new(self, triple, _depth + 1)))
            }
        }
    }

    fn iri(text: &str) -> Result<Iri<&str>, BridgeError> {
        Iri::parse(text).map_err(|_| BridgeError::InvalidIri)
    }

    fn check_depth(&self, depth: usize) -> Result<(), BridgeError> {
        if depth > self.limits.depth {
            return Err(BridgeError::DepthExceeded);
        }
        Ok(())
    }
}

struct Budget(usize);

impl Budget {
    fn copy(&mut self, text: &str) -> Result<String, BridgeError> {
        self.0 = self
            .0
            .checked_sub(text.len())
            .ok_or(BridgeError::OwnedBytesExceeded)?;
        Ok(text.to_owned())
    }
}
