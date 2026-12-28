//! The parts of one stored literal, independent of which storage view holds it.
#[cfg(feature = "rdf-12")]
use oxigraph::model::BaseDirection as StorageDirection;
use oxigraph::model::LiteralRef;
use rdf_structural_model::{BaseDirection, LanguageTag, Literal, LiteralFacets, LiteralMetadata};

use super::{BorrowedTerm, ExactExtension, TermBridge};
use crate::TermBridgeError;

/// A stored literal's exact lexical form, explicit datatype and facets.
///
/// `datatype` is `None` for simple and language-tagged strings and `Some`
/// whenever the literal was written with a datatype, `xsd:string` included.
#[derive(Debug, Clone, Copy)]
pub(super) struct StoredLiteral<'a> {
    value: &'a str,
    datatype: Option<&'a str>,
    language: Option<&'a str>,
    direction: Option<BaseDirection>,
}

impl<'a> StoredLiteral<'a> {
    pub(super) const fn new(
        value: &'a str,
        datatype: Option<&'a str>,
        language: Option<&'a str>,
        direction: Option<BaseDirection>,
    ) -> Self {
        Self {
            value,
            datatype,
            language,
            direction,
        }
    }

    /// The parts of a borrowed storage-model literal.
    pub(super) fn of(literal: LiteralRef<'a>) -> Self {
        Self::new(
            literal.value(),
            literal
                .has_explicit_datatype()
                .then(|| literal.datatype().as_str()),
            literal.language_tag().map(|tag| tag.text()),
            Self::direction_of(literal),
        )
    }

    #[cfg(feature = "rdf-12")]
    fn direction_of(literal: LiteralRef<'a>) -> Option<BaseDirection> {
        literal.direction().map(Self::model_direction)
    }

    #[cfg(not(feature = "rdf-12"))]
    const fn direction_of(_: LiteralRef<'a>) -> Option<BaseDirection> {
        None
    }

    /// The model direction of a storage direction.
    #[cfg(feature = "rdf-12")]
    pub(super) const fn model_direction(direction: StorageDirection) -> BaseDirection {
        match direction {
            StorageDirection::Ltr => BaseDirection::Ltr,
            StorageDirection::Rtl => BaseDirection::Rtl,
        }
    }

    /// The borrowed model term, without copying the lexical form.
    pub(super) fn term(self, bridge: &'a TermBridge) -> Result<BorrowedTerm<'a>, TermBridgeError> {
        let metadata = match (self.datatype, self.language, self.direction) {
            (Some(datatype), None, None) if datatype == bridge.xsd_string().as_str() => {
                return Ok(BorrowedTerm::Extension(ExactExtension::ExplicitString(
                    self.value,
                )));
            }
            (Some(datatype), None, None) => {
                LiteralMetadata::new(TermBridge::iri(datatype)?, LiteralFacets::None)
            }
            (None, None, None) => LiteralMetadata::new(bridge.xsd_string(), LiteralFacets::None),
            (None, Some(language), None) => LiteralMetadata::new(
                bridge.rdf_lang_string(),
                LiteralFacets::Language(Self::language(language)?),
            ),
            (None, Some(language), Some(direction)) => LiteralMetadata::new(
                bridge.rdf_dir_lang_string(),
                LiteralFacets::Directional {
                    language: Self::language(language)?,
                    direction,
                },
            ),
            (Some(_), Some(_), _) => return Err(TermBridgeError::DatatypeWithLanguage),
            (_, None, Some(_)) => return Err(TermBridgeError::DirectionWithoutLanguage),
        };
        Ok(BorrowedTerm::Literal(Literal::try_new(
            self.value, metadata,
        )?))
    }

    fn language(tag: &'a str) -> Result<LanguageTag<&'a str>, TermBridgeError> {
        LanguageTag::try_new(tag).map_err(|_| TermBridgeError::InvalidLanguageTag {
            tag: tag.to_owned(),
        })
    }
}
