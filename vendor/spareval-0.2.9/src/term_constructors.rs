//! IRI, BNODE, STRDT and STRLANG with the arguments that RDFLib accepts.
//!
//! SPARQL 1.1 defines them for fewer types and has an error for the others. Section 17.6
//! allows an implementation to return a value instead of such an error. Where a W3C test
//! wants the error, there is one, although RDFLib returns a value.

use oxiri::{Iri, IriRef};
use oxrdf::vocab::xsd;
use oxrdf::{BlankNode, Literal, NamedNode, Term};
use rand::random;
use sha2::{Digest, Sha256};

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

/// The blank nodes of BNODE with an argument, for one evaluation of a query or of an operation
/// of an update: one for each literal, and none that exists elsewhere.
#[derive(Clone, Copy)]
pub struct BlankNodes {
    /// Without this secret, no text can be chosen that gives the name of an existing node.
    secret: u128,
}

impl BlankNodes {
    pub fn new() -> Self {
        Self { secret: random() }
    }

    /// The name is a hash, so nothing is kept for each literal.
    pub fn of(self, term: &Term) -> Option<BlankNode> {
        let Term::Literal(literal) = term else {
            return None;
        };
        let mut hash = Sha256::new();
        hash.update(self.secret.to_le_bytes());
        hash.update(literal.value());
        // Not in UTF-8, so the parts cannot run into each other.
        hash.update([0xFF]);
        hash.update(literal.datatype().as_str());
        if let Some(language) = literal.language() {
            hash.update([0xFF]);
            hash.update(language.to_ascii_lowercase());
        }
        #[cfg(feature = "sparql-12")]
        if let Some(direction) = literal.direction() {
            hash.update([0xFF]);
            hash.update(direction.to_string());
        }
        let digest = hash.finalize();
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        // RDF/XML needs a name that starts with a letter: a to f in hexadecimal.
        id[0] = 0xA0 + (digest[16] % 6) * 0x10 + (id[0] & 0x0F);
        Some(BlankNode::new_from_unique_id(u128::from_be_bytes(id)))
    }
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
