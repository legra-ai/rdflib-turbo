//! Typed failures of the adapter and of term conversion.
use oxigraph::store::StorageError;
use rdf_structural_model::ModelError;

/// A term that cannot cross between the storage encoding and model terms.
///
/// Every refusal is explicit; the bridge never substitutes, drops or
/// normalizes a term to make it fit.
#[derive(Debug, thiserror::Error)]
pub enum TermBridgeError {
    /// Storage holds an IRI that is not an absolute RFC 3987 IRI, such as a
    /// relative reference accepted unchecked by the store.
    #[error("stored IRI {iri:?} is not an absolute IRI")]
    NotAbsoluteIri {
        /// The exact stored text.
        iri: String,
    },
    /// Storage holds a language tag that is not well-formed BCP 47.
    #[error("stored language tag {tag:?} is not well-formed")]
    InvalidLanguageTag {
        /// The exact stored tag.
        tag: String,
    },
    /// A model language tag the storage tag parser refuses.
    #[error("language tag {tag:?} is refused by the storage encoding")]
    StorageLanguageTag {
        /// The model tag spelling.
        tag: String,
    },
    /// The model refuses a stored value (facets, empty blank node, nesting).
    #[error(transparent)]
    Model(#[from] ModelError),
    /// A stored literal has both a datatype and a language tag.
    #[error("stored literal has both an explicit datatype and a language tag")]
    DatatypeWithLanguage,
    /// A stored literal has a base direction but no language tag.
    #[error("stored literal has a base direction without a language tag")]
    DirectionWithoutLanguage,
    /// A model blank node from another scope; storage has one blank-node domain.
    #[error("blank node scope {scope:?} differs from the store scope")]
    ForeignBlankNodeScope {
        /// The foreign scope IRI.
        scope: String,
    },
    /// A literal or triple term in a graph-name position.
    #[error("only IRIs and blank nodes can name a stored graph")]
    InvalidGraphName,
    /// A triple term whose subject or predicate is not standard RDF 1.2.
    #[error("a stored triple term needs an IRI or blank-node subject and an IRI predicate")]
    NonStandardTripleTerm,
    /// This build stores no RDF 1.2 triple terms (`rdf-12` is off).
    #[error("triple terms require the rdf-12 storage encoding")]
    TripleTermsUnsupported,
    /// This build stores no directional literals (`rdf-12` is off).
    #[error("directional literals require the rdf-12 storage encoding")]
    DirectionalLiteralsUnsupported,
}

/// A storage or conversion failure of an adapter operation.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The underlying store failed; reads never turn this into an omission.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// A term could not be converted.
    #[error(transparent)]
    Bridge(#[from] TermBridgeError),
}
