//! Owned model terms from borrowed ones, for callers that keep terms.
use iri_rfc3987::Iri;
use rdf_structural_model::{
    BlankNodeId, LanguageTag, Literal, LiteralFacets, LiteralMetadata, ModelError,
};

use super::{
    BorrowedGraphName, BorrowedQuad, BorrowedTerm, BorrowedTriple, OwnedGraphName, OwnedQuad,
    OwnedTerm, OwnedTriple,
};

/// Copy a borrowed model value into an owned one, exactly.
///
/// This is the one place lexical text is copied: owned reads copy each
/// payload once, from the leased storage text into the model value.
pub trait IntoOwnedModel {
    /// The owned value.
    type Owned;

    /// Copy every payload; identity, spelling and structure are unchanged.
    ///
    /// # Errors
    /// Never for values the bridge produced; the model revalidates checked
    /// parts (language tags, facets, blank-node labels) on construction.
    fn into_owned_model(self) -> Result<Self::Owned, ModelError>;
}

impl IntoOwnedModel for BorrowedTerm<'_> {
    type Owned = OwnedTerm;

    fn into_owned_model(self) -> Result<OwnedTerm, ModelError> {
        Ok(match self {
            Self::Iri(iri) => OwnedTerm::Iri(iri.into()),
            Self::BlankNode(blank) => OwnedTerm::BlankNode(BlankNodeId::try_new(
                Iri::from(*blank.scope()),
                blank.label().to_owned(),
            )?),
            Self::Literal(literal) => OwnedTerm::Literal(literal.into_owned_model()?),
            Self::Triple(triple) => OwnedTerm::Triple(Box::new(triple.into_owned_model()?)),
            Self::Extension(extension) => OwnedTerm::Extension(extension.into_owned()),
        })
    }
}

impl IntoOwnedModel for BorrowedTriple<'_> {
    type Owned = OwnedTriple;

    fn into_owned_model(self) -> Result<OwnedTriple, ModelError> {
        let (subject, predicate, object) = self.into_parts();
        Ok(OwnedTriple::new(
            subject.into_owned_model()?,
            predicate.into_owned_model()?,
            object.into_owned_model()?,
        ))
    }
}

impl IntoOwnedModel for BorrowedGraphName<'_> {
    type Owned = OwnedGraphName;

    fn into_owned_model(self) -> Result<OwnedGraphName, ModelError> {
        Ok(match self {
            Self::Default => OwnedGraphName::Default,
            Self::Term(term) => OwnedGraphName::Term(term.into_owned_model()?),
        })
    }
}

impl IntoOwnedModel for BorrowedQuad<'_> {
    type Owned = OwnedQuad;

    fn into_owned_model(self) -> Result<OwnedQuad, ModelError> {
        let (triple, graph) = self.into_parts();
        Ok(OwnedQuad::new(
            triple.into_owned_model()?,
            graph.into_owned_model()?,
        ))
    }
}

impl IntoOwnedModel for Literal<&str> {
    type Owned = Literal;

    fn into_owned_model(self) -> Result<Literal, ModelError> {
        let metadata = self.metadata();
        let tag = |tag: &LanguageTag<&str>| LanguageTag::try_new(tag.as_str().to_owned());
        let facets = match metadata.facets() {
            LiteralFacets::None => LiteralFacets::None,
            LiteralFacets::Language(language) => LiteralFacets::Language(tag(language)?),
            LiteralFacets::Directional {
                language,
                direction,
            } => LiteralFacets::Directional {
                language: tag(language)?,
                direction: *direction,
            },
        };
        Literal::try_new(
            self.lexical().to_owned(),
            LiteralMetadata::new(Iri::from(*metadata.datatype()), facets),
        )
    }
}
