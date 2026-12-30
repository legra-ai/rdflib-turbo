use oxrdf::{Literal as NativeLiteral, LiteralRef, NamedNode};
use rdf_structural_model::{LanguageTag, Literal, LiteralFacets, LiteralMetadata, TermView};

use crate::{BridgeError, Budget, ExactExtension, TermBridge, View};

impl TermBridge<'_> {
    pub(super) fn literal_view<'a>(
        &'a self,
        native: LiteralRef<'a>,
    ) -> Result<View<'a>, BridgeError> {
        let facets = match native.language_tag() {
            None => {
                if !native.has_explicit_datatype() {
                    return Ok(TermView::Extension(ExactExtension::SimpleString(
                        native.value(),
                    )));
                }
                LiteralFacets::None
            }
            Some(tag) => {
                let language = LanguageTag::try_new(tag.text())?;
                #[cfg(feature = "rdf-12")]
                if let Some(direction) = native.direction() {
                    return Ok(TermView::Literal(Literal::try_new(
                        native.value(),
                        LiteralMetadata::new(
                            Self::iri(native.datatype().as_str())?,
                            LiteralFacets::Directional {
                                language,
                                direction: match direction {
                                    oxrdf::BaseDirection::Ltr => {
                                        rdf_structural_model::BaseDirection::Ltr
                                    }
                                    oxrdf::BaseDirection::Rtl => {
                                        rdf_structural_model::BaseDirection::Rtl
                                    }
                                },
                            },
                        ),
                    )?));
                }
                LiteralFacets::Language(language)
            }
        };
        Ok(TermView::Literal(Literal::try_new(
            native.value(),
            LiteralMetadata::new(Self::iri(native.datatype().as_str())?, facets),
        )?))
    }

    pub(super) fn own_literal(
        literal: &Literal<&str>,
        budget: &mut Budget,
    ) -> Result<Literal, BridgeError> {
        let lexical = budget.copy(literal.lexical())?;
        let datatype = Self::iri(literal.metadata().datatype().as_str())?;
        let datatype = iri_rfc3987::Iri::<String>::parse_owned(budget.copy(datatype.as_str())?)
            .map_err(|_| BridgeError::InvalidIri)?;
        let facets = match literal.metadata().facets() {
            LiteralFacets::None => LiteralFacets::None,
            LiteralFacets::Language(tag) => {
                LiteralFacets::Language(LanguageTag::try_new(budget.copy(tag.as_str())?)?)
            }
            LiteralFacets::Directional {
                language,
                direction,
            } => LiteralFacets::Directional {
                language: LanguageTag::try_new(budget.copy(language.as_str())?)?,
                direction: *direction,
            },
        };
        Ok(Literal::try_new(
            lexical,
            LiteralMetadata::new(datatype, facets),
        )?)
    }

    pub(super) fn native_literal(
        literal: &Literal,
        budget: &mut Budget,
    ) -> Result<NativeLiteral, BridgeError> {
        let lexical = budget.copy(literal.lexical())?;
        // Metadata has already been checked by the shared model. Unchecked
        // native construction intentionally avoids lowercasing its spelling.
        match literal.metadata().facets() {
            LiteralFacets::None => Ok(NativeLiteral::new_typed_literal(
                lexical,
                NamedNode::new_unchecked(budget.copy(literal.metadata().datatype().as_str())?),
            )),
            LiteralFacets::Language(tag) => {
                Ok(NativeLiteral::new_language_tagged_literal_unchecked(
                    lexical,
                    budget.copy(tag.as_str())?,
                ))
            }
            LiteralFacets::Directional {
                language,
                direction,
            } => {
                #[cfg(feature = "rdf-12")]
                {
                    Ok(
                        NativeLiteral::new_directional_language_tagged_literal_unchecked(
                            lexical,
                            budget.copy(language.as_str())?,
                            match direction {
                                rdf_structural_model::BaseDirection::Ltr => {
                                    oxrdf::BaseDirection::Ltr
                                }
                                rdf_structural_model::BaseDirection::Rtl => {
                                    oxrdf::BaseDirection::Rtl
                                }
                            },
                        ),
                    )
                }
                #[cfg(not(feature = "rdf-12"))]
                {
                    let _ = (language, direction);
                    Err(BridgeError::Rdf12Disabled)
                }
            }
        }
    }
}
