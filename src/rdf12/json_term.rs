//! The typed JSON term transport read by `rdflib_turbo._operations._term`.
use oxigraph::model::{Term, TermRef, TripleRef};
use serde::Serialize;

use super::Direction;

/// One RDF term in the SPARQL 1.2 Results JSON shape, with exact literal identity.
///
/// Unlike the standard writer, an explicit `xsd:string` keeps its datatype,
/// because RDFLib term identity distinguishes it from the simple literal.
#[derive(Serialize)]
#[serde(tag = "type")]
pub(crate) enum JsonTerm<'a> {
    #[serde(rename = "uri")]
    Uri { value: &'a str },
    #[serde(rename = "bnode")]
    Blank { value: &'a str },
    #[serde(rename = "literal")]
    Literal {
        value: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        datatype: Option<&'a str>,
        #[serde(rename = "xml:lang", skip_serializing_if = "Option::is_none")]
        language: Option<&'a str>,
        #[serde(rename = "its:dir", skip_serializing_if = "Option::is_none")]
        direction: Option<&'static str>,
    },
    #[serde(rename = "triple")]
    Triple { value: Box<JsonTriple<'a>> },
}

/// The three components of a triple term.
#[derive(Serialize)]
pub(crate) struct JsonTriple<'a> {
    subject: JsonTerm<'a>,
    predicate: JsonTerm<'a>,
    object: JsonTerm<'a>,
}

impl<'a> JsonTerm<'a> {
    pub(crate) fn new(term: TermRef<'a>) -> Self {
        match term {
            TermRef::NamedNode(node) => Self::Uri {
                value: node.as_str(),
            },
            TermRef::BlankNode(node) => Self::Blank {
                value: node.as_str(),
            },
            TermRef::Literal(literal) => Self::Literal {
                value: literal.value(),
                datatype: (literal.language_tag().is_none() && literal.has_explicit_datatype())
                    .then(|| literal.datatype().as_str()),
                language: literal.language_tag().map(|tag| tag.text()),
                direction: literal.direction().map(|d| Direction::from(d).word()),
            },
            TermRef::Triple(triple) => Self::Triple {
                value: Box::new(JsonTriple::new(triple.as_ref())),
            },
        }
    }
}

impl<'a> JsonTriple<'a> {
    fn new(triple: TripleRef<'a>) -> Self {
        Self {
            subject: JsonTerm::new(triple.subject.into()),
            predicate: JsonTerm::new(triple.predicate.into()),
            object: JsonTerm::new(triple.object),
        }
    }
}

impl<'a> From<&'a Term> for JsonTerm<'a> {
    fn from(term: &'a Term) -> Self {
        Self::new(term.as_ref())
    }
}
