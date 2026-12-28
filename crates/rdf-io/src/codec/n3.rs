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
use crate::n3::{FormulaStatement, N3Term};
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
        Ok(self.prefixes())
    }

    /// Read the document with its formulas and variables. Return the number of
    /// formulas too, which are numbered from one.
    pub(crate) fn read_formulas<E: From<ParseError>>(
        mut self,
        sink: impl FnMut(FormulaStatement<'_>) -> Result<(), E>,
    ) -> Result<(Prefixes, u64), E> {
        let formulas = ready(self.formula_statements(sink))?;
        Ok((self.prefixes(), formulas))
    }

    fn prefixes(&self) -> Prefixes {
        self.reader
            .prefixes()
            .iter()
            .map(|binding| {
                (
                    binding.label().as_str().to_owned(),
                    binding.namespace().as_str().to_owned(),
                )
            })
            .collect()
    }

    async fn statements<E: From<ParseError>>(
        &mut self,
        mut sink: impl FnMut(GeneralizedQuadRef<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut places = Places::default();
        let failure = loop {
            match self.reader.lend_item().await {
                Ok(Some(Item::Statement(statement))) => {
                    if statement.formula.is_document() {
                        sink(
                            self.terms
                                .quad(&statement, &mut places, self.skip_formulas)?,
                        )?;
                    }
                }
                Ok(Some(Item::FormulaStart { .. })) if !self.skip_formulas => {
                    return Err(ParseError::Formula.into());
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

    async fn formula_statements<E: From<ParseError>>(
        &mut self,
        mut sink: impl FnMut(FormulaStatement<'_>) -> Result<(), E>,
    ) -> Result<u64, E> {
        let mut places = Places::default();
        let mut formulas = 0;
        let failure = loop {
            match self.reader.lend_item().await {
                Ok(Some(Item::Statement(statement))) => {
                    sink(self.terms.formula_statement(&statement, &mut places)?)?;
                }
                Ok(Some(Item::FormulaStart { formula, .. })) => {
                    formulas = formulas.max(formula.get());
                }
                Ok(Some(Item::FormulaEnd { .. } | Item::Quantifier(_))) => {}
                Ok(None) => return Ok(formulas),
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
    blank_nodes: BlankNodes,
}

impl Terms<'_> {
    /// A statement of the document itself.
    fn quad<'a>(
        &'a self,
        statement: &Statement<'a>,
        places: &'a mut Places,
        formula_names: bool,
    ) -> Result<GeneralizedQuadRef<'a>, ParseError> {
        Self::check_positions(statement)?;
        let term = |term, place| match term {
            Term::Formula(formula) if formula_names => Ok(self.formula_name(formula, place)),
            term => self.term(term, statement.formula, place),
        };
        Ok(GeneralizedQuadRef {
            subject: term(statement.subject, &mut places.subject)?,
            predicate: term(statement.predicate, &mut places.predicate)?,
            object: term(statement.object, &mut places.object)?,
            graph_name: self.default_graph,
        })
    }

    fn formula_statement<'a>(
        &'a self,
        statement: &Statement<'a>,
        places: &'a mut Places,
    ) -> Result<FormulaStatement<'a>, ParseError> {
        Self::check_positions(statement)?;
        let term = |term, place| {
            Ok::<_, ParseError>(match term {
                Term::Formula(formula) => N3Term::Formula(formula.get()),
                Term::Variable(variable) if variable.kind() == VariableKind::Quick => {
                    N3Term::Variable(variable.name())
                }
                Term::Variable(variable) if variable.kind() == VariableKind::Universal => {
                    let name = variable.name();
                    N3Term::Variable(name.rsplit_once('#').map_or(name, |(_, local)| local))
                }
                term => N3Term::Rdf(self.term(term, statement.formula, place)?),
            })
        };
        Ok(FormulaStatement {
            formula: statement.formula.get(),
            subject: term(statement.subject, &mut places.subject)?,
            predicate: term(statement.predicate, &mut places.predicate)?,
            object: term(statement.object, &mut places.object)?,
        })
    }

    fn check_positions(statement: &Statement<'_>) -> Result<(), ParseError> {
        for (term, position) in [
            (statement.subject, "subjects"),
            (statement.predicate, "predicates"),
        ] {
            if matches!(term, Term::Triple(_)) {
                return Err(ParseError::misplaced("triple terms", position));
            }
        }
        Ok(())
    }

    /// The term as RDF has it, in a statement of `formula`.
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
            Term::Variable(variable) if variable.kind() == VariableKind::Existential => {
                match self.existential(variable, formula) {
                    Some(blank) => blank.into(),
                    None => {
                        return Ok(oxrdf::NamedNodeRef::new_unchecked(variable.name()).into());
                    }
                }
            }
            Term::Formula(_) | Term::Variable(_) => return Err(ParseError::Formula),
            Term::Triple(triple) => self.triple(triple, formula, 1)?.into(),
        };
        Ok(place.term.insert(owned).as_ref())
    }

    /// A label counts in one formula. No label has a brace, so the names made
    /// here meet no label of the document.
    fn blank(&self, blank: BlankNodeView<'_>) -> BlankNode {
        if !blank.formula().is_document() {
            let name = format!("{}{}", blank.formula(), blank.label());
            return self.blank_nodes.identity(&name, || None);
        }
        self.blank_nodes.identity(blank.label(), || {
            (blank.origin() == BlankNodeOrigin::Labelled).then(|| Cow::Borrowed(blank.label()))
        })
    }

    fn formula_name<'a>(&self, formula: FormulaId, place: &'a mut Place) -> TermRef<'a> {
        let name = self.blank_nodes.identity(&formula.to_string(), || None);
        place.term.insert(name.into()).as_ref()
    }

    /// The blank node for a name of `@forSome`. RDFLib keeps such a name as an
    /// IRI in the formulas within the one that declares it: `None`.
    fn existential(&self, variable: VariableView<'_>, formula: FormulaId) -> Option<BlankNode> {
        (variable.scope() == formula).then(|| {
            let name = format!("{formula}<{}", variable.name());
            self.blank_nodes.identity(&name, || None)
        })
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
                Term::Variable(variable) if variable.kind() == VariableKind::Existential => {
                    match self.existential(variable, formula) {
                        Some(blank) => blank.into(),
                        None => NamedNode::new_unchecked(variable.name()).into(),
                    }
                }
                Term::Variable(_) => return Err(ParseError::misplaced("variables", position)),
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
