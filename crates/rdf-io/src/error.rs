//! Why a document could not be read or written.

use std::string::FromUtf8Error;

use oxrdf::QuadRef;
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
    /// The document is not in UTF-8, although it is read as UTF-8.
    #[error(transparent)]
    Utf8(#[from] FromUtf8Error),
    /// The N3 document has a formula or a variable, and the caller keeps RDF
    /// only. [`DocumentParser::parse_formulas`](crate::DocumentParser::parse_formulas)
    /// reads it.
    #[error("N3 formulas ({{ ... }}) and variables (?x) need a Graph or a Dataset")]
    Formula,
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

    /// N3 terms go anywhere, RDF terms do not.
    pub(crate) fn misplaced(terms: &str, position: &str) -> Self {
        Self::Syntax(format!("{terms} are not allowed in regular RDF {position}"))
    }

    /// The text of a document in UTF-8. The error keeps a copy of the document
    /// for the caller's own exception.
    ///
    /// # Errors
    ///
    /// [`Self::Utf8`] if the bytes are not UTF-8.
    pub fn check_utf_8(document: &[u8]) -> Result<&str, Self> {
        std::str::from_utf8(document)
            .map_err(|_| String::from_utf8(document.to_vec()).unwrap_err().into())
    }

    /// A codec's reason with the place it was found.
    pub(crate) fn at(reason: impl std::fmt::Display, place: Option<DocumentPosition>) -> Self {
        Self::Syntax(match place {
            Some(place) => format!("Parser error at {place}: {reason}"),
            None => reason.to_string(),
        })
    }
}

impl WriteError {
    /// The statement has a term that no document can say: the store takes any
    /// blank node label, and `rdf:langString` without a language.
    pub(crate) fn term(quad: QuadRef<'_>) -> Self {
        Self::Unwritable(format!("RDF has no syntax for a term of: {quad}"))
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
