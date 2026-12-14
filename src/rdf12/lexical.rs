//! Owned RDF terms from exact stored lexical terms, under the shared nesting bound.
use oxigraph::model::{BlankNode, Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use oxigraph::store::{LexicalTerm, TermText};
use rdf_structural_model::NestingDepth;

use super::{Direction, NestingTooDeep};

/// Rebuilds the exact oxrdf term of a stored lexical term.
pub(crate) trait LexicalTermExt {
    /// The owned term, refusing nesting beyond the shared limit.
    fn to_term(&self) -> Result<Term, NestingTooDeep>;
}

impl LexicalTermExt for LexicalTerm {
    fn to_term(&self) -> Result<Term, NestingTooDeep> {
        owned(self, NestingDepth::ROOT)
    }
}

/// The literal spelled by stored text; an empty datatype is the simple literal.
fn literal(
    value: &TermText,
    datatype: Option<&TermText>,
    language: Option<&TermText>,
    direction: Option<Direction>,
) -> Literal {
    match (language, direction) {
        (Some(language), Some(direction)) => {
            Literal::new_directional_language_tagged_literal_unchecked(
                value.as_str(),
                language.as_str(),
                direction.base(),
            )
        }
        (Some(language), None) => {
            Literal::new_language_tagged_literal_unchecked(value.as_str(), language.as_str())
        }
        (None, _) => match datatype.filter(|datatype| !datatype.as_str().is_empty()) {
            Some(datatype) => Literal::new_typed_literal(
                value.as_str(),
                NamedNode::new_unchecked(datatype.as_str()),
            ),
            None => Literal::new_simple_literal(value.as_str()),
        },
    }
}

fn owned(term: &LexicalTerm, depth: NestingDepth) -> Result<Term, NestingTooDeep> {
    Ok(match term {
        LexicalTerm::NamedNode(value) => NamedNode::new_unchecked(value.as_str()).into(),
        LexicalTerm::BlankNode(value) => BlankNode::new_unchecked(value.as_str()).into(),
        LexicalTerm::Literal {
            value,
            datatype,
            language,
            direction,
        } => literal(
            value,
            datatype.as_ref(),
            language.as_ref(),
            direction.map(Direction::from),
        )
        .into(),
        LexicalTerm::Triple(parts) => {
            let depth = NestingTooDeep::descend(depth)?;
            let [subject, predicate, object] = parts.as_ref();
            let subject = match owned(subject, depth)? {
                Term::NamedNode(node) => NamedOrBlankNode::from(node),
                Term::BlankNode(node) => NamedOrBlankNode::from(node),
                _ => unreachable!("storage encodes triple-term subjects as IRIs or blank nodes"),
            };
            let Term::NamedNode(predicate) = owned(predicate, depth)? else {
                unreachable!("storage encodes triple-term predicates as IRIs")
            };
            Triple::new(subject, predicate, owned(object, depth)?).into()
        }
    })
}
