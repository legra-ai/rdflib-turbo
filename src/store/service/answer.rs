//! The answers of endpoints, as the engine reads them.

use std::collections::HashMap;
use std::sync::Arc;

use oxigraph::model::{BlankNode, NamedNode, Term, Triple, Variable};
use oxigraph::sparql::results::{
    QueryResultsFormat, QueryResultsParser, SliceQueryResultsParserOutput,
};
use oxigraph::sparql::{DefaultServiceHandler, QuerySolution, QuerySolutionIter};
use oxiri::Iri;
use rdf_structural_model::MAX_TRIPLE_TERM_DEPTH;
use spargebra::algebra::GraphPattern;
use spargebra::term::TriplePattern;

use crate::Result;
use crate::rdf12::NestingTooDeep;
use crate::store::operations::invalid;

type Row = Vec<Option<Term>>;

/// All solutions of one `SERVICE`.
pub(super) struct Table {
    variables: Arc<[Variable]>,
    // The rows of an endpoint that the statement asked for, as with all query results.
    rows: Vec<Row>,
}

impl Table {
    pub(super) fn new(variables: Vec<Variable>, rows: Vec<Row>) -> Self {
        Self {
            variables: variables.into(),
            rows,
        }
    }

    /// What a failed `SERVICE SILENT` gives instead: one solution without values.
    pub(super) fn failed(self) -> Self {
        let nothing = vec![None; self.variables.len()];
        Self {
            rows: vec![nothing],
            ..self
        }
    }

    /// A pattern with these variables, from which the engine learns which of them are
    /// always bound. It chooses the join by that.
    pub(super) fn shape(&self) -> GraphPattern {
        let node = NamedNode::new_unchecked("urn:x-service:shape");
        let pattern = |variable: &Variable| TriplePattern {
            subject: node.clone().into(),
            predicate: node.clone().into(),
            object: variable.clone().into(),
        };
        let (bound, optional): (Vec<_>, Vec<_>) = self
            .variables
            .iter()
            .enumerate()
            .partition(|(column, _)| self.rows.iter().all(|row| row[*column].is_some()));
        optional.into_iter().fold(
            GraphPattern::Bgp {
                patterns: bound.into_iter().map(|(_, name)| pattern(name)).collect(),
            },
            |left, (_, name)| GraphPattern::LeftJoin {
                left: Box::new(left),
                right: Box::new(GraphPattern::Bgp {
                    patterns: vec![pattern(name)],
                }),
                expression: None,
            },
        )
    }
}

/// The tables of the services that have their answer, by the name in the algebra.
#[derive(Clone, Default)]
pub(super) struct Answers(HashMap<String, Arc<Table>>);

impl Answers {
    pub(super) fn insert(&mut self, id: String, table: Table) {
        self.0.insert(id, Arc::new(table));
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    /// The solutions of a service that has its answer.
    pub(super) fn solutions(&self, id: &str) -> Option<QuerySolutionIter<'static>> {
        let table = Arc::clone(self.0.get(id)?);
        let variables = table.variables.clone();
        Some(QuerySolutionIter::new(
            variables.clone(),
            (0..table.rows.len()).map(move |row| {
                Ok(QuerySolution::from((
                    variables.clone(),
                    table.rows[row].clone(),
                )))
            }),
        ))
    }
}

/// The engine asked for a service that has no answer.
#[derive(Debug, thiserror::Error)]
#[error("SERVICE {0} is not supported here")]
pub(super) struct Unanswered(String);

impl DefaultServiceHandler for Answers {
    type Error = Unanswered;

    fn handle(
        &self,
        name: &NamedNode,
        _: &GraphPattern,
        _: Option<&Iri<String>>,
    ) -> std::result::Result<QuerySolutionIter<'static>, Unanswered> {
        self.solutions(name.as_str())
            .ok_or_else(|| Unanswered(name.to_string()))
    }

    fn has_fixed_solutions(&self) -> bool {
        true
    }
}

/// Refuse an answer that nests deeper than our triple terms may, in a term or elsewhere, before
/// any code follows it.
fn check_nesting(source: &[u8]) -> Result<()> {
    // The braces and brackets around a term, and those that each triple term adds.
    const AROUND: usize = 5;
    const EACH: usize = 2;
    let limit = MAX_TRIPLE_TERM_DEPTH.get();
    let (mut depth, mut text, mut escaped) = (0_usize, false, false);
    for byte in source {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if text => escaped = true,
            b'"' => text = !text,
            _ if text => {}
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > AROUND + EACH * limit {
            return Err(NestingTooDeep {
                depth: limit + 1,
                limit,
            }
            .into());
        }
    }
    Ok(())
}

/// Read a SPARQL JSON answer: the values of the given variables, in that order.
///
/// What is wrong with the answer is a `ValueError` in Python.
pub(super) fn read(source: &[u8], variables: &[Variable]) -> Result<Vec<Row>> {
    check_nesting(source)?;
    let unreadable = |error: &dyn std::fmt::Display| {
        invalid(format!(
            "SERVICE reads SPARQL results in JSON only: {error}"
        ))
    };
    let parsed = QueryResultsParser::from_format(QueryResultsFormat::Json)
        .for_slice(source)
        .map_err(|error| unreadable(&error))?;
    let SliceQueryResultsParserOutput::Solutions(solutions) = parsed else {
        return Err(invalid("it has no solutions"));
    };
    let mut nodes = BlankNodes::default();
    solutions
        .map(|solution| {
            let solution = solution.map_err(|error| unreadable(&error))?;
            Ok(variables
                .iter()
                .map(|variable| solution.get(variable).map(|term| nodes.rename(term)))
                .collect())
        })
        .collect()
}

/// New names for the blank nodes of one answer. They are never nodes of ours.
#[derive(Default)]
struct BlankNodes(HashMap<BlankNode, BlankNode>);

impl BlankNodes {
    fn rename(&mut self, term: &Term) -> Term {
        match term {
            Term::BlankNode(node) => self.node(node).into(),
            Term::Triple(triple) => Term::Triple(Box::new(Triple {
                subject: match &triple.subject {
                    oxigraph::model::NamedOrBlankNode::BlankNode(node) => self.node(node).into(),
                    subject @ oxigraph::model::NamedOrBlankNode::NamedNode(_) => subject.clone(),
                },
                predicate: triple.predicate.clone(),
                object: self.rename(&triple.object),
            })),
            term => term.clone(),
        }
    }

    fn node(&mut self, node: &BlankNode) -> BlankNode {
        self.0.entry(node.clone()).or_default().clone()
    }
}
