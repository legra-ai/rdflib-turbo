//! Notation3 input.
//!
//! No codec reads N3 yet, so this module calls Oxigraph's N3 parser. It is
//! the only one that does: a codec replaces the body of [`N3Document`].

use std::collections::HashMap;

use oxrdf::{BlankNode, GraphName, NamedNode, NamedOrBlankNode, Quad, QuadRef, Term, Triple};
use oxttl::N3Parser;
use oxttl::n3::{N3Quad, N3Term, SliceN3Parser};

use crate::parser::Prefixes;
use crate::{DocumentParser, ParseError};

/// One N3 document in memory.
pub(crate) struct N3Document<'a> {
    statements: SliceN3Parser<'a>,
    terms: RdfTerms,
    /// Whether a formula is only a name here, and its statements are left out.
    skip_formulas: bool,
}

impl<'a> N3Document<'a> {
    pub(crate) fn new(parser: &DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        let mut n3 = N3Parser::new();
        if let Some(base) = parser.base {
            n3 = n3
                .with_base_iri(base)
                .map_err(|error| ParseError::BaseIri(error.to_string()))?;
        }
        Ok(Self {
            statements: n3.for_slice(text),
            terms: RdfTerms {
                default_graph: parser.default_graph.clone(),
                formulas: parser.formulas && parser.named_graphs,
                renamed: parser.rename_blank_nodes.then(HashMap::new),
            },
            skip_formulas: parser.skip_formulas,
        })
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        mut sink: impl FnMut(QuadRef<'_>) -> Result<(), E>,
    ) -> Result<Prefixes, E> {
        for statement in self.statements.by_ref() {
            let statement = statement.map_err(|error| ParseError::Syntax(error.to_string()))?;
            // The parser puts the statements of a formula in a graph, and no others.
            if self.skip_formulas && !statement.graph_name.is_default_graph() {
                continue;
            }
            sink(self.terms.quad(statement)?.as_ref())?;
        }
        Ok(self
            .statements
            .prefixes()
            .map(|(prefix, namespace)| (prefix.to_owned(), namespace.to_owned()))
            .collect())
    }
}

/// N3 terms as RDF terms. N3 allows more than RDF does.
struct RdfTerms {
    default_graph: GraphName,
    /// Whether the caller has a place for the statements of a formula.
    formulas: bool,
    /// The new identity of each blank node, if they are renamed.
    /// bounded: the blank nodes of the document in memory.
    renamed: Option<HashMap<BlankNode, BlankNode>>,
}

impl RdfTerms {
    fn quad(&mut self, quad: N3Quad) -> Result<Quad, ParseError> {
        Ok(Quad {
            subject: match quad.subject {
                N3Term::NamedNode(node) => node.into(),
                N3Term::BlankNode(node) => self.blank(node).into(),
                other => return Err(Self::misplaced(&other, "subjects")),
            },
            predicate: match quad.predicate {
                N3Term::NamedNode(node) => node,
                other => return Err(Self::misplaced(&other, "predicates")),
            },
            object: match quad.object {
                N3Term::NamedNode(node) => node.into(),
                N3Term::BlankNode(node) => self.blank(node).into(),
                N3Term::Literal(literal) => literal.into(),
                N3Term::Triple(triple) => self.triple(*triple).into(),
                other @ N3Term::Variable(_) => return Err(Self::misplaced(&other, "objects")),
            },
            // A formula is a graph that the parser names with a blank node.
            graph_name: match quad.graph_name {
                GraphName::DefaultGraph => self.default_graph.clone(),
                _ if !self.formulas => return Err(ParseError::formula()),
                GraphName::NamedNode(node) => node.into(),
                GraphName::BlankNode(node) => self.blank(node).into(),
            },
        })
    }

    fn misplaced(term: &N3Term, position: &str) -> ParseError {
        let kind = match term {
            N3Term::NamedNode(_) => "IRIs",
            N3Term::BlankNode(_) => "blank nodes",
            N3Term::Literal(_) => "literals",
            N3Term::Triple(_) => "triple terms",
            N3Term::Variable(_) => "variables",
        };
        ParseError::Syntax(format!("{kind} are not allowed in regular RDF {position}"))
    }

    fn blank(&mut self, node: BlankNode) -> BlankNode {
        match &mut self.renamed {
            Some(renamed) => renamed.entry(node).or_default().clone(),
            None => node,
        }
    }

    fn triple(&mut self, triple: Triple) -> Triple {
        let subject: NamedOrBlankNode = match triple.subject {
            NamedOrBlankNode::NamedNode(node) => node.into(),
            NamedOrBlankNode::BlankNode(node) => self.blank(node).into(),
        };
        let predicate: NamedNode = triple.predicate;
        let object: Term = match triple.object {
            Term::BlankNode(node) => self.blank(node).into(),
            Term::Triple(triple) => self.triple(*triple).into(),
            term @ (Term::NamedNode(_) | Term::Literal(_)) => term,
        };
        Triple::new(subject, predicate, object)
    }
}
