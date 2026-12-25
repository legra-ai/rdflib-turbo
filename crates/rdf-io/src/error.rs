//! Why a document could not be read or written.

use rdf_structural_model::DocumentPosition;

/// Why a document could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    /// The base IRI that the caller supplied is not an IRI.
    #[error("{0}")]
    BaseIri(String),
    /// The document is not valid in its syntax.
    #[error("{0}")]
    Syntax(String),
    /// Triple terms nest deeper than the shared model allows.
    #[error("triple term nesting exceeds the limit of {limit}")]
    TripleTermNesting {
        /// The deepest nesting allowed.
        limit: usize,
    },
}

impl ParseError {
    /// A graph name in a document that must be one graph.
    pub(crate) fn named_graph() -> Self {
        Self::Syntax("Named graphs are not allowed".into())
    }

    /// A codec's reason with the place it was found.
    pub(crate) fn at(reason: impl std::fmt::Display, place: Option<DocumentPosition>) -> Self {
        Self::Syntax(match place {
            Some(place) => format!("Parser error at {place}: {reason}"),
            None => reason.to_string(),
        })
    }
}

/// Why a document could not be written.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The syntax holds one graph and the statement is in another.
    #[error("Only quads in the default graph can be serialized to an RDF graph format")]
    NamedGraph,
    /// The syntax cannot express the statement.
    #[error("{0}")]
    Unwritable(String),
}
