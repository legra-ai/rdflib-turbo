//! Notation3.

use std::borrow::Cow;

use oxrdf::{BlankNode, GeneralizedQuadRef, GraphNameRef, NamedNode, NamedOrBlankNode, TermRef};
use rdf_n3_codec::{
    BlankNodeView, FormulaId, ImpliedBy, Item, LiteralView, N3Reader, ReadLimits, Statement, Term,
    TripleView, VariableKind, VariableView,
};
use rdf_structural_model::{BlankNodeOrigin, DatatypeOrigin};

use super::blank_nodes::BlankNodes;
use super::ready::ready;
use super::statements::literal_ref;
use super::{LENGTH_LIMIT, TRIPLE_TERM_LIMIT};
use crate::parser::Prefixes;
use crate::{DocumentParser, ParseError};

/// One N3 document in memory.
pub(crate) struct N3Document<'a> {
    reader: N3Reader<&'a [u8]>,
    terms: Terms<'a>,
    /// Whether a formula is only a name here, and its statements are left out.
    skip_formulas: bool,
}

impl<'a> N3Document<'a> {
    pub(crate) fn new(parser: &'a DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        let mut reader = N3Reader::new(
            text.as_bytes(),
            ReadLimits {
                token_bytes: LENGTH_LIMIT,
                prefixes: usize::MAX,
            },
        )
        // As RDFLib reads `<=`: the same statement as `=>`, turned around.
        .with_implied_by(ImpliedBy::ReversedImplies)
        // Formulas and lists nest on the heap, so they need no limit.
        .with_nesting_limit(usize::MAX)
        .with_quantifier_limit(usize::MAX);
        if let Some(base) = parser.base_iri()? {
            reader = reader.with_base(base);
        }
        Ok(Self {
            reader,
            terms: Terms {
                default_graph: parser.default_graph.as_ref(),
                formulas: parser.formulas && parser.named_graphs,
                blank_nodes: BlankNodes::new(!parser.rename_blank_nodes),
            },
            skip_formulas: parser.skip_formulas,
        })
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        sink: impl FnMut(GeneralizedQuadRef<'_>) -> Result<(), E>,
    ) -> Result<Prefixes, E> {
        ready(self.statements(sink))?;
        Ok(self
            .reader
            .prefixes()
            .iter()
            .map(|binding| {
                (
                    binding.label().as_str().to_owned(),
                    binding.namespace().as_str().to_owned(),
                )
            })
            .collect())
    }

    async fn statements<E: From<ParseError>>(
        &mut self,
        mut sink: impl FnMut(GeneralizedQuadRef<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut places = Places::default();
        let failure = loop {
            match self.reader.lend_item().await {
                Ok(Some(Item::Statement(statement))) => {
                    if !self.skip_formulas || statement.formula.is_document() {
                        sink(self.terms.quad(&statement, &mut places)?)?;
                    }
                }
                Ok(Some(
                    Item::FormulaStart { .. } | Item::FormulaEnd { .. } | Item::Quantifier(_),
                )) => {}
                Ok(None) => return Ok(()),
                Err(error) => break error,
            }
        };
        Err(ParseError::at(failure, self.reader.error_position()).into())
    }
}

/// What the terms of one statement borrow that the codec does not lend.
#[derive(Default)]
struct Places {
    subject: Place,
    predicate: Place,
    object: Place,
    graph: Option<BlankNode>,
}

#[derive(Default)]
struct Place {
    term: Option<oxrdf::Term>,
    /// A language tag in lower case.
    language: String,
}

/// N3 terms as the store's terms.
struct Terms<'p> {
    default_graph: GraphNameRef<'p>,
    /// Whether the caller has a place for the statements of a formula.
    formulas: bool,
    blank_nodes: BlankNodes,
}

impl Terms<'_> {
    fn quad<'a>(
        &'a self,
        statement: &Statement<'a>,
        places: &'a mut Places,
    ) -> Result<GeneralizedQuadRef<'a>, ParseError> {
        for (term, position) in [
            (statement.subject, "subjects"),
            (statement.predicate, "predicates"),
        ] {
            if matches!(term, Term::Triple(_)) {
                return Err(ParseError::misplaced("triple terms", position));
            }
        }
        Ok(GeneralizedQuadRef {
            subject: self.term(statement.subject, statement.formula, &mut places.subject)?,
            predicate: self.term(
                statement.predicate,
                statement.formula,
                &mut places.predicate,
            )?,
            object: self.term(statement.object, statement.formula, &mut places.object)?,
            graph_name: if statement.formula.is_document() {
                self.default_graph
            } else if self.formulas {
                places
                    .graph
                    .insert(self.formula(statement.formula))
                    .as_ref()
                    .into()
            } else {
                return Err(ParseError::formula());
            },
        })
    }

    fn term<'a>(
        &self,
        term: Term<'a>,
        formula: FormulaId,
        place: &'a mut Place,
    ) -> Result<TermRef<'a>, ParseError> {
        let owned = match term {
            Term::Iri(iri) => {
                return Ok(oxrdf::NamedNodeRef::new_unchecked(iri.as_str()).into());
            }
            Term::Literal(literal) => return Ok(Self::literal(literal, &mut place.language).into()),
            Term::BlankNode(blank) => self.blank(blank).into(),
            Term::Formula(formula) => self.formula(formula).into(),
            Term::Variable(variable) => match self.existential(variable, formula)? {
                Some(blank) => blank.into(),
                None => {
                    return Ok(oxrdf::NamedNodeRef::new_unchecked(variable.name()).into());
                }
            },
            Term::Triple(triple) => self.triple(triple, formula, 1)?.into(),
        };
        Ok(place.term.insert(owned).as_ref())
    }

    fn blank(&self, blank: BlankNodeView<'_>) -> BlankNode {
        self.blank_nodes.identity(blank.label(), || {
            (blank.origin() == BlankNodeOrigin::Labelled).then(|| Cow::Borrowed(blank.label()))
        })
    }

    /// The name of the graph for a formula. No label has a brace.
    fn formula(&self, formula: FormulaId) -> BlankNode {
        self.blank_nodes.identity(&formula.to_string(), || None)
    }

    /// The blank node for a name of `@forSome`. RDFLib keeps such a name as an
    /// IRI in the formulas within the one that declares it: `None`.
    fn existential(
        &self,
        variable: VariableView<'_>,
        formula: FormulaId,
    ) -> Result<Option<BlankNode>, ParseError> {
        if variable.kind() != VariableKind::Existential {
            return Err(ParseError::variable());
        }
        Ok((variable.scope() == formula).then(|| {
            // No label has a brace.
            let name = format!("{formula}{}", variable.name());
            self.blank_nodes.identity(&name, || None)
        }))
    }

    fn literal<'a>(literal: LiteralView<'a>, language: &'a mut String) -> oxrdf::LiteralRef<'a> {
        literal_ref(
            literal.lexical(),
            literal.datatype().as_str(),
            literal.datatype_origin() == DatatypeOrigin::Written,
            literal
                .language()
                .map(|tag| (tag.as_str(), literal.direction())),
            language,
        )
    }

    /// `depth` counts this triple term and the ones around it.
    fn triple(
        &self,
        triple: TripleView<'_>,
        formula: FormulaId,
        depth: usize,
    ) -> Result<oxrdf::Triple, ParseError> {
        if depth > TRIPLE_TERM_LIMIT {
            return Err(ParseError::TripleTermNesting {
                limit: TRIPLE_TERM_LIMIT,
            });
        }
        let node = |term, position| -> Result<NamedOrBlankNode, ParseError> {
            Ok(match term {
                Term::Iri(iri) => NamedNode::new_unchecked(iri.as_str()).into(),
                Term::BlankNode(blank) => self.blank(blank).into(),
                Term::Variable(variable) => match self.existential(variable, formula)? {
                    Some(blank) => blank.into(),
                    None => NamedNode::new_unchecked(variable.name()).into(),
                },
                Term::Formula(_) => return Err(ParseError::misplaced("formulas", position)),
                Term::Literal(_) => return Err(ParseError::misplaced("literals", position)),
                Term::Triple(_) => return Err(ParseError::misplaced("triple terms", position)),
            })
        };
        let subject = node(triple.subject(), "subjects")?;
        let NamedOrBlankNode::NamedNode(predicate) = node(triple.predicate(), "predicates")? else {
            return Err(ParseError::misplaced("blank nodes", "predicates"));
        };
        let object: oxrdf::Term = match triple.object() {
            Term::Literal(literal) => Self::literal(literal, &mut String::new())
                .into_owned()
                .into(),
            Term::Triple(nested) => self.triple(nested, formula, depth + 1)?.into(),
            object => node(object, "objects")?.into(),
        };
        Ok(oxrdf::Triple::new(subject, predicate, object))
    }
}
