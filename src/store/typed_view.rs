//! Shared validation over borrowed RDF text; input ownership stays with its caller.
use std::borrow::Cow;

use oxigraph::model::{BlankNodeRef, LiteralRef, NamedNodeRef, NamedOrBlankNodeRef, Term, TermRef};
use oxilangtag::LanguageTag;

use super::input_triple::InputTriple;
use super::operations::invalid;
use crate::rdf12::Direction;
use crate::{Error, Result};

#[derive(Clone, Copy)]
pub(super) struct TermView<'a> {
    kind: &'a str,
    value: &'a str,
    datatype: Option<&'a str>,
    language: Option<&'a str>,
}

#[derive(Clone, Copy)]
pub(super) enum Position {
    Data,
    GraphName,
}

pub(super) enum Kind {
    Iri,
    Blank,
    Literal,
    /// An RDF 1.2 language-tagged literal with a base direction.
    DirectionalLiteral(Direction),
    /// An RDF 1.2 triple term; the value is its JSON (see `input_triple`).
    Triple,
}

impl<'a> TermView<'a> {
    pub(super) fn new(
        kind: &'a str,
        value: &'a str,
        datatype: Option<&'a str>,
        language: Option<&'a str>,
    ) -> Self {
        Self {
            kind,
            value,
            datatype,
            language,
        }
    }

    pub(super) fn validate(self, position: Position) -> Result<Kind> {
        let kind = match self.kind {
            "uri" if self.datatype.is_none() && self.language.is_none() => Kind::Iri,
            "bnode" if self.datatype.is_none() && self.language.is_none() => Kind::Blank,
            "literal" => {
                self.validate_language()?;
                Kind::Literal
            }
            "literal-ltr" | "literal-rtl" => {
                if self.language.is_none() {
                    return Err(Error::Invalid(
                        "A directional literal requires a language tag".into(),
                    ));
                }
                self.validate_language()?;
                Kind::DirectionalLiteral(Direction::parse(&self.kind["literal-".len()..])?)
            }
            "triple" if self.datatype.is_none() && self.language.is_none() => Kind::Triple,
            _ => return Err(Error::Invalid("Invalid RDF term tuple".into())),
        };
        if matches!(position, Position::GraphName) && !matches!(kind, Kind::Iri | Kind::Blank) {
            return Err(Error::Invalid(
                "Graph name must be an IRI or blank node".into(),
            ));
        }
        Ok(kind)
    }

    fn validate_language(self) -> Result<()> {
        if let Some(language) = self.language {
            if self.datatype.is_some() {
                return Err(Error::Invalid(
                    "Literal cannot supply datatype and language".into(),
                ));
            }
            // BCP47 is case insensitive; use the same parser as the model constructor.
            LanguageTag::parse(language).map_err(invalid)?;
        }
        Ok(())
    }
}

pub(super) struct PreparedTerm<'a> {
    source: TermView<'a>,
    kind: Kind,
    language: Option<Cow<'a, str>>,
    // bounded: one triple term of at most MAX_TRIPLE_TERM_DEPTH levels.
    triple: Option<Term>,
}

impl<'a> PreparedTerm<'a> {
    pub(super) fn new(source: TermView<'a>, position: Position) -> Result<Self> {
        let kind = source.validate(position)?;
        let language = source.language.map(|language| {
            if language.bytes().any(|byte| byte.is_ascii_uppercase()) {
                Cow::Owned(language.to_ascii_lowercase())
            } else {
                Cow::Borrowed(language)
            }
        });
        let triple = matches!(kind, Kind::Triple)
            .then(|| InputTriple::parse(source.value))
            .transpose()?;
        Ok(Self {
            source,
            kind,
            language,
            triple,
        })
    }

    pub(super) fn term_ref(&self) -> TermRef<'_> {
        match self.kind {
            Kind::Iri => NamedNodeRef::new_unchecked(self.source.value).into(),
            Kind::Blank => BlankNodeRef::new_unchecked(self.source.value).into(),
            Kind::DirectionalLiteral(direction) => {
                LiteralRef::new_directional_language_tagged_literal_unchecked(
                    self.source.value,
                    self.language
                        .as_deref()
                        .expect("validated directional language"),
                    direction.base(),
                )
                .into()
            }
            Kind::Triple => self.triple.as_ref().expect("parsed triple term").as_ref(),
            Kind::Literal => {
                if let Some(language) = &self.language {
                    LiteralRef::new_language_tagged_literal_unchecked(self.source.value, language)
                        .into()
                } else if let Some(datatype) = self.source.datatype {
                    LiteralRef::new_typed_literal(
                        self.source.value,
                        NamedNodeRef::new_unchecked(datatype),
                    )
                    .into()
                } else {
                    LiteralRef::new_simple_literal(self.source.value).into()
                }
            }
        }
    }

    pub(super) fn graph_name_ref(&self) -> NamedOrBlankNodeRef<'_> {
        match self.term_ref() {
            TermRef::NamedNode(node) => node.into(),
            TermRef::BlankNode(node) => node.into(),
            _ => unreachable!("graph name was validated before preparing this term"),
        }
    }
}

#[cfg(test)]
#[path = "typed_view_tests.rs"]
mod tests;
