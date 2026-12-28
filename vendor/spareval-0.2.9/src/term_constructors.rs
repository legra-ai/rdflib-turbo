//! IRI, BNODE, STRDT and STRLANG with the arguments that RDFLib accepts.
//!
//! SPARQL 1.1 defines them for fewer types and has an error for the others. Section 17.6
//! allows an implementation to return a value instead of such an error. Where a W3C test
//! wants the error, there is one, although RDFLib returns a value.

use crate::dataset::ExpressionTerm;
use md5::{Digest, Md5};
use oxiri::{Iri, IriRef};
use oxrdf::vocab::xsd;
use oxrdf::{BlankNode, Literal, NamedNode, NamedNodeRef, Term};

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

/// A cast to xsd:string writes the value and not the text of the literal: XPath and XQuery
/// Functions 3.1, section 19.1, to which section 17.5 of SPARQL refers.
pub fn value_text(term: ExpressionTerm) -> String {
    let scientific = match &term {
        ExpressionTerm::DoubleLiteral(value) => {
            let value = f64::from(*value);
            has_exponent(value).then(|| format!("{value:E}"))
        }
        ExpressionTerm::FloatLiteral(value) => {
            let value = f32::from(*value);
            has_exponent(value.into()).then(|| format!("{value:E}"))
        }
        _ => None,
    };
    match scientific {
        Some(number) if number.contains('.') => number,
        Some(number) => number.replace('E', ".0E"),
        None => match term.into() {
            Term::Literal(literal) if is_calendar(literal.datatype()) => in_utc(literal.value()),
            term => text(term),
        },
    }
}

fn is_calendar(datatype: NamedNodeRef<'_>) -> bool {
    [xsd::DATE_TIME, xsd::DATE, xsd::TIME, xsd::G_YEAR, xsd::G_YEAR_MONTH].contains(&datatype)
        || [xsd::G_MONTH, xsd::G_MONTH_DAY, xsd::G_DAY].contains(&datatype)
}

/// XPath writes the time zone of UTC as Z.
fn in_utc(text: &str) -> String {
    text.strip_suffix("+00:00")
        .or_else(|| text.strip_suffix("-00:00"))
        .map_or_else(|| text.to_owned(), |date| format!("{date}Z"))
}

/// Is it too large or too small to be written as a decimal number?
fn has_exponent(value: f64) -> bool {
    value.is_finite() && value != 0.0 && !(0.000_001..1_000_000.0).contains(&value.abs())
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
pub fn language_literal(value: String, language: Term) -> Option<Literal> {
    let language = match language {
        term @ Term::Literal(_) => text(term),
        _ => return None,
    };
    Literal::new_language_tagged_literal(value, language).ok()
}
