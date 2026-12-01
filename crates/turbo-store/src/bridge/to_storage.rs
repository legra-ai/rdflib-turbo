//! Writes: model terms to owned storage terms, exact lexical forms preserved.
use borrow_or_share::Bos;
#[cfg(feature = "rdf-12")]
use oxigraph::model::{BaseDirection as StorageDirection, NamedOrBlankNode, Triple};
use oxigraph::model::{
    BlankNode, GeneralizedQuad as StorageQuad, GraphName, Literal as StorageLiteral, NamedNode,
    Term, vocab::xsd,
};
#[cfg(feature = "rdf-12")]
use rdf_structural_model::BaseDirection;
use rdf_structural_model::{
    GeneralizedGraphName, GeneralizedQuad, GeneralizedTerm, GeneralizedTriple, Literal,
    LiteralFacets, XSD_STRING,
};

use super::{ExactPayload, TermBridge};
use crate::TermBridgeError;

impl TermBridge {
    /// The owned storage term of a model term.
    ///
    /// # Errors
    /// [`TermBridgeError`] for a blank node from another scope, a language tag
    /// the storage parser refuses, or an RDF 1.2 form this build cannot store.
    pub fn storage_term<Text, Extension>(
        &self,
        term: &GeneralizedTerm<Text, Extension>,
    ) -> Result<Term, TermBridgeError>
    where
        Text: Bos<str> + AsRef<str>,
        Extension: ExactPayload,
    {
        Ok(match term {
            GeneralizedTerm::Iri(iri) => NamedNode::new_unchecked(iri.as_str()).into(),
            GeneralizedTerm::BlankNode(blank) => {
                BlankNode::new_unchecked(self.blank_label(blank)?).into()
            }
            GeneralizedTerm::Literal(literal) => Self::storage_literal(literal)?.into(),
            GeneralizedTerm::Triple(triple) => self.storage_triple(triple)?,
            GeneralizedTerm::Extension(extension) => {
                StorageLiteral::new_typed_literal(extension.explicit_string(), xsd::STRING).into()
            }
        })
    }

    /// The owned storage graph name of a model graph name.
    ///
    /// # Errors
    /// [`TermBridgeError::InvalidGraphName`] for a literal, triple term or
    /// extension, and the blank-node errors of [`Self::storage_term`].
    pub fn storage_graph_name<Text, Extension>(
        &self,
        graph: &GeneralizedGraphName<Text, Extension>,
    ) -> Result<GraphName, TermBridgeError>
    where
        Text: Bos<str> + AsRef<str>,
        Extension: ExactPayload,
    {
        match graph {
            GeneralizedGraphName::Default => Ok(GraphName::DefaultGraph),
            GeneralizedGraphName::Term(GeneralizedTerm::Iri(iri)) => {
                Ok(NamedNode::new_unchecked(iri.as_str()).into())
            }
            GeneralizedGraphName::Term(GeneralizedTerm::BlankNode(blank)) => {
                Ok(BlankNode::new_unchecked(self.blank_label(blank)?).into())
            }
            GeneralizedGraphName::Term(_) => Err(TermBridgeError::InvalidGraphName),
        }
    }

    /// The owned generalized storage quad of a model quad.
    ///
    /// # Errors
    /// Any error of [`Self::storage_term`] or [`Self::storage_graph_name`].
    pub fn storage_quad<Text, Extension>(
        &self,
        quad: &GeneralizedQuad<Text, Extension>,
    ) -> Result<StorageQuad, TermBridgeError>
    where
        Text: Bos<str> + AsRef<str>,
        Extension: ExactPayload,
    {
        let triple = quad.triple();
        Ok(StorageQuad::new(
            self.storage_term(triple.subject())?,
            self.storage_term(triple.predicate())?,
            self.storage_term(triple.object())?,
            self.storage_graph_name(quad.graph())?,
        ))
    }

    fn storage_literal<Text>(literal: &Literal<Text>) -> Result<StorageLiteral, TermBridgeError>
    where
        Text: Bos<str> + AsRef<str>,
    {
        let lexical = literal.lexical();
        let metadata = literal.metadata();
        match metadata.facets() {
            LiteralFacets::None if metadata.datatype().as_str() == XSD_STRING => {
                Ok(StorageLiteral::new_simple_literal(lexical))
            }
            LiteralFacets::None => Ok(StorageLiteral::new_typed_literal(
                lexical,
                NamedNode::new_unchecked(metadata.datatype().as_str()),
            )),
            LiteralFacets::Language(language) => {
                StorageLiteral::new_language_tagged_literal(lexical, language.as_str()).map_err(
                    |_| TermBridgeError::StorageLanguageTag {
                        tag: language.as_str().to_owned(),
                    },
                )
            }
            #[cfg(feature = "rdf-12")]
            LiteralFacets::Directional {
                language,
                direction,
            } => StorageLiteral::new_directional_language_tagged_literal(
                lexical,
                language.as_str(),
                match direction {
                    BaseDirection::Ltr => StorageDirection::Ltr,
                    BaseDirection::Rtl => StorageDirection::Rtl,
                },
            )
            .map_err(|_| TermBridgeError::StorageLanguageTag {
                tag: language.as_str().to_owned(),
            }),
            #[cfg(not(feature = "rdf-12"))]
            LiteralFacets::Directional { .. } => {
                Err(TermBridgeError::DirectionalLiteralsUnsupported)
            }
        }
    }

    #[cfg(feature = "rdf-12")]
    fn storage_triple<Text, Extension>(
        &self,
        triple: &GeneralizedTriple<Text, Extension>,
    ) -> Result<Term, TermBridgeError>
    where
        Text: Bos<str> + AsRef<str>,
        Extension: ExactPayload,
    {
        let subject = match self.storage_term(triple.subject())? {
            Term::NamedNode(node) => NamedOrBlankNode::NamedNode(node),
            Term::BlankNode(node) => NamedOrBlankNode::BlankNode(node),
            _ => return Err(TermBridgeError::NonStandardTripleTerm),
        };
        let Term::NamedNode(predicate) = self.storage_term(triple.predicate())? else {
            return Err(TermBridgeError::NonStandardTripleTerm);
        };
        let object = self.storage_term(triple.object())?;
        Ok(Triple::new(subject, predicate, object).into())
    }

    #[cfg(not(feature = "rdf-12"))]
    #[expect(
        clippy::unused_self,
        reason = "same signature as the rdf-12 conversion"
    )]
    fn storage_triple<Text, Extension>(
        &self,
        _: &GeneralizedTriple<Text, Extension>,
    ) -> Result<Term, TermBridgeError>
    where
        Text: Bos<str> + AsRef<str>,
    {
        Err(TermBridgeError::TripleTermsUnsupported)
    }
}
