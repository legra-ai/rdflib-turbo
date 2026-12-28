//! IRI, BNODE, STRDT and STRLANG with the arguments that RDFLib accepts.
//!
//! SPARQL 1.1 defines them for fewer types and has an error for the others. Section 17.6
//! allows an implementation to return a value instead of such an error. Where a W3C test
//! wants the error, there is one, although RDFLib returns a value.

use md5::{Digest, Md5};
use oxiri::{Iri, IriRef};
use oxrdf::vocab::xsd;
use oxrdf::{BlankNode, Literal, NamedNode, Term};

/// The text of a literal or IRI, or the label of a blank node.
pub fn text(term: Term) -> String {
    match term {
        Term::NamedNode(term) => term.into_string(),
        Term::BlankNode(term) => term.into_string(),
        Term::Literal(term) => term.destruct().0,
        #[cfg(feature = "sparql-12")]
        term @ Term::Triple(_) => term.to_string(),
    }
}

/// The text of a literal of any type as an IRI, resolved if the query has a base IRI.
pub fn iri(term: Term, base: Option<&Iri<String>>) -> Option<NamedNode> {
    let text = match term {
        Term::NamedNode(iri) => return Some(iri),
        term @ Term::Literal(_) => text(term),
        _ => return None,
    };
    if let Some(iri) = base.and_then(|base| base.resolve(&text).ok()) {
        return Some(iri.into());
    }
    relative_iri(text)
}

/// A text without characters that no IRI has, such as spaces.
fn relative_iri(text: String) -> Option<NamedNode> {
    // A colon in the first segment, as in 04:05:06, is only valid after "./".
    (IriRef::parse(text.as_str()).is_ok() || IriRef::parse(format!("./{text}")).is_ok())
        .then(|| NamedNode::new_unchecked(text))
}

/// The blank node of a literal: one for each term.
pub fn blank_node(term: &Term) -> Option<BlankNode> {
    let Term::Literal(literal) = term else {
        return None;
    };
    if literal.datatype() == xsd::STRING
        && let Ok(node) = BlankNode::new(literal.value())
    {
        return Some(node);
    }
    let digest = Md5::new().chain_update(term.to_string()).finalize();
    Some(BlankNode::new_unchecked(format!(
        "literal{}",
        hex::encode(digest)
    )))
}

/// Only a text without a language can get a datatype: W3C tests strdt01 and strdt03-rdf11.
pub fn typed_literal(value: Term, datatype: Term) -> Option<Literal> {
    let value = match value {
        Term::Literal(value) if value.datatype() == xsd::STRING => value.destruct().0,
        _ => return None,
    };
    let datatype = match datatype {
        Term::NamedNode(datatype) => datatype,
        Term::Literal(datatype) if datatype.value().is_empty() => {
            return Some(Literal::new_simple_literal(value));
        }
        datatype @ Term::Literal(_) => relative_iri(text(datatype))?,
        _ => return None,
    };
    Some(Literal::new_typed_literal(value, datatype))
}

/// An empty language is an error: W3C test lang-basedir/strlang.
/// RDFLib's STRLANG makes the tag lower case.
pub fn language_literal(value: String, language: Term) -> Option<Literal> {
    let language = match language {
        term @ Term::Literal(_) => text(term),
        _ => return None,
    };
    Literal::new_language_tagged_literal(value, language.to_ascii_lowercase()).ok()
}
