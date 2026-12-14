//! RDF 1.2 triple terms sent by Python as typed JSON (ADR 0086).
//!
//! A Python `TripleTerm` crosses every tuple boundary as kind `triple` whose
//! value is the JSON form of its three components. Leaves reuse the exact
//! RDF 1.1 validation of [`super::typed`], so lexical forms are never
//! normalized, and nesting is refused beyond the shared model limit.
use oxigraph::model::{NamedOrBlankNode, Term, Triple};
use rdf_structural_model::NestingDepth;
use serde::Deserialize;

use super::operations::invalid;
use crate::rdf12::NestingTooDeep;
use crate::{Error, Result};

/// The three components of a triple term.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputTriple {
    subject: InputLeaf,
    predicate: InputLeaf,
    object: InputLeaf,
}

/// One component, in the SPARQL 1.2 Results JSON term shape.
#[derive(Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum InputLeaf {
    #[serde(rename = "uri")]
    Uri { value: String },
    #[serde(rename = "bnode")]
    Blank { value: String },
    #[serde(rename = "literal")]
    Literal {
        value: String,
        datatype: Option<String>,
        #[serde(rename = "xml:lang")]
        language: Option<String>,
        #[serde(rename = "its:dir")]
        direction: Option<String>,
    },
    #[serde(rename = "triple")]
    Triple { value: Box<InputTriple> },
}

impl InputTriple {
    /// Parses the JSON value of a `triple` term tuple into its exact term.
    pub(super) fn parse(source: &str) -> Result<Term> {
        serde_json::from_str::<Self>(source)
            .map_err(invalid)?
            .term(NestingDepth::ROOT)
    }

    /// The triple term one level below `depth`.
    pub(super) fn term(self, depth: NestingDepth) -> Result<Term> {
        let depth = NestingTooDeep::descend(depth)?;
        let subject = match self.subject.term(depth)? {
            Term::NamedNode(node) => NamedOrBlankNode::from(node),
            Term::BlankNode(node) => NamedOrBlankNode::from(node),
            _ => {
                return Err(Error::Invalid(
                    "A triple term subject must be an IRI or blank node".into(),
                ));
            }
        };
        let Term::NamedNode(predicate) = self.predicate.term(depth)? else {
            return Err(Error::Invalid(
                "A triple term predicate must be an IRI".into(),
            ));
        };
        Ok(Triple::new(subject, predicate, self.object.term(depth)?).into())
    }
}

impl InputLeaf {
    fn term(self, depth: NestingDepth) -> Result<Term> {
        match self {
            Self::Uri { value } => super::typed::term(("uri".into(), value, None, None)),
            Self::Blank { value } => super::typed::term(("bnode".into(), value, None, None)),
            Self::Literal {
                value,
                datatype,
                language,
                direction,
            } => {
                let kind = match direction.as_deref() {
                    None => "literal",
                    Some("ltr") => "literal-ltr",
                    Some("rtl") => "literal-rtl",
                    Some(other) => {
                        return Err(Error::Invalid(format!(
                            "Base direction must be 'ltr' or 'rtl', not {other:?}"
                        )));
                    }
                };
                super::typed::term((kind.into(), value, datatype, language))
            }
            Self::Triple { value } => value.term(depth),
        }
    }
}
