//! A query or update whose `SERVICE` parts get their answers one after the other.

use std::collections::{HashMap, HashSet};

use oxigraph::model::{Term, Variable};
use oxigraph::store::Transaction;
use spargebra::algebra::{GraphPattern, QueryDataset};
use spargebra::term::{GroundTerm, NamedNodePattern};
use spargebra::{GraphUpdateOperation, Query, ServiceCall, SparqlParser, Update};

use super::answer::{Answers, Table};
use super::pattern::{Node, PatternExt, ServicesMut};
use super::reader::{Question, Scope, rows};
use super::round::Round;
use super::site::Site;
use crate::store::functions::Functions;
use crate::store::operations::{invalid, runtime};
use crate::store::output::solutions_text;
use crate::{Error, Result};

enum Algebra {
    Query(Box<Query>),
    Update(Update),
}

pub(super) struct Statement {
    algebra: Algebra,
    calls: HashMap<String, ServiceCall>,
    /// The names of the calls, in the order of the text.
    order: Vec<String>,
    scope: Scope,
    answers: Answers,
    asked: Vec<Asked>,
}

/// The rows that an update asked a service for, to compare them in its transaction.
#[derive(Clone)]
struct Asked {
    question: Question,
    rows: HashSet<Vec<Term>>,
}

impl Statement {
    /// Parse a query, or give `None` if it has no `SERVICE`.
    pub(super) fn query(source: &str, scope: Scope) -> Result<Option<Self>> {
        let (query, calls) = Self::parser(&scope)
            .parse_query_with_services(source)
            .map_err(invalid)?;
        Self::new(Algebra::Query(Box::new(query)), calls, scope)
    }

    /// Parse an update, or give `None` if it has no `SERVICE`.
    pub(super) fn update(source: &str, scope: Scope) -> Result<Option<Self>> {
        let (update, calls) = Self::parser(&scope)
            .parse_update_with_services(source)
            .map_err(invalid)?;
        Self::new(Algebra::Update(update), calls, scope)
    }

    fn parser(scope: &Scope) -> SparqlParser {
        let parser = SparqlParser::new();
        if scope.bindings.is_some() {
            parser.with_rdflib_query_context()
        } else {
            parser
        }
    }

    fn new(algebra: Algebra, calls: Vec<ServiceCall>, scope: Scope) -> Result<Option<Self>> {
        if calls.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            algebra,
            order: calls
                .iter()
                .map(|call| call.id.as_str().to_owned())
                .collect(),
            calls: calls
                .into_iter()
                .map(|call| (call.id.as_str().to_owned(), call))
                .collect(),
            scope,
            answers: Answers::default(),
            asked: Vec::new(),
        }))
    }

    /// The patterns of the statement, with the place of their operation and its dataset.
    fn patterns(&self) -> Vec<(usize, &GraphPattern, Option<&QueryDataset>)> {
        match &self.algebra {
            Algebra::Query(query) => {
                let (Query::Select {
                    dataset, pattern, ..
                }
                | Query::Construct {
                    dataset, pattern, ..
                }
                | Query::Describe {
                    dataset, pattern, ..
                }
                | Query::Ask {
                    dataset, pattern, ..
                }) = query.as_ref();
                vec![(0, pattern, dataset.as_ref())]
            }
            Algebra::Update(update) => update
                .operations
                .iter()
                .enumerate()
                .filter_map(|(place, operation)| match operation {
                    GraphUpdateOperation::DeleteInsert { using, pattern, .. } => {
                        Some((place, pattern.as_ref(), using.as_ref()))
                    }
                    _ => None,
                })
                .collect(),
        }
    }

    /// The next service to ask, with the query for the values it gets, if any.
    pub(super) fn next(&self) -> Result<Option<(Site, Option<Question>)>> {
        let open = |id: &str| self.calls.contains_key(id) && !self.answers.contains(id);
        let Some((place, site, dataset)) =
            self.patterns()
                .into_iter()
                .find_map(|(place, pattern, dataset)| {
                    Site::find(pattern, self.given(), &open).map(|site| (place, site, dataset))
                })
        else {
            return Ok(None);
        };
        if place > 0 && site.reads_data() {
            return Err(Error::Unsupported(
                "SERVICE needs values from the graph after an earlier operation of the same \
                 update: send it as an update of its own"
                    .into(),
            ));
        }
        let question = site.context.clone().map(|context| {
            let variables = site.keys();
            let exists = variables.is_empty();
            let mut pattern = GraphPattern::Distinct {
                inner: Box::new(GraphPattern::Project {
                    inner: Box::new(context),
                    variables,
                }),
            };
            if exists {
                pattern = GraphPattern::Slice {
                    inner: Box::new(pattern),
                    start: 0,
                    length: Some(1),
                };
            }
            Question::new(
                Query::Select {
                    dataset: dataset.cloned(),
                    pattern,
                    base_iri: None,
                },
                &self.scope,
                &self.answers,
            )
        });
        Ok(Some((site, question)))
    }

    /// The initial bindings, which every solution has.
    fn given(&self) -> Option<GraphPattern> {
        let (variables, row): (Vec<Variable>, Vec<Option<GroundTerm>>) = self
            .scope
            .bindings
            .iter()
            .flatten()
            .filter_map(|(variable, term)| {
                let term = GroundTerm::try_from(term.clone()).ok()?;
                Some((variable.clone(), Some(term)))
            })
            .unzip();
        (!variables.is_empty()).then(|| GraphPattern::Values {
            variables,
            bindings: vec![row],
        })
    }

    pub(super) fn round(
        &mut self,
        site: Site,
        asked: Option<(Question, Vec<Vec<Term>>)>,
    ) -> Result<Round> {
        let call = self
            .calls
            .get(&site.id)
            .cloned()
            .ok_or_else(|| runtime("Unknown SERVICE"))?;
        let rows = asked.map(|(question, rows)| {
            if matches!(self.algebra, Algebra::Update(_)) {
                self.asked.push(Asked {
                    question,
                    rows: rows.iter().cloned().collect(),
                });
            }
            rows
        });
        Ok(Round::new(site, call, rows))
    }

    /// The address to ask, or an error if a variable names it.
    pub(super) fn endpoint(&self, id: &str) -> Result<&str> {
        match self.calls.get(id).map(|call| &call.name) {
            Some(NamedNodePattern::NamedNode(name)) => Ok(name.as_str()),
            Some(NamedNodePattern::Variable(variable)) => Err(Error::Unsupported(format!(
                "SERVICE with the variable {variable} as its endpoint"
            ))),
            None => Err(runtime("Unknown SERVICE")),
        }
    }

    /// Give a service its solutions.
    pub(super) fn resolve(&mut self, id: String, table: Table) {
        let shape = table.shape();
        match &mut self.algebra {
            Algebra::Query(query) => {
                let (Query::Select { pattern, .. }
                | Query::Construct { pattern, .. }
                | Query::Describe { pattern, .. }
                | Query::Ask { pattern, .. }) = query.as_mut();
                replace(pattern, &id, &shape);
            }
            Algebra::Update(update) => {
                for operation in &mut update.operations {
                    if let GraphUpdateOperation::DeleteInsert { pattern, .. } = operation {
                        replace(pattern, &id, &shape);
                    }
                }
            }
        }
        self.answers.insert(id, table);
    }

    /// Each service in the order of the text: its endpoint, where its pattern starts, the
    /// pattern, and its solutions.
    ///
    /// A service inside another one is not in it: the endpoint of the outer one asks it.
    pub(super) fn tables(&self) -> Result<Vec<(String, usize, String, String)>> {
        self.order
            .iter()
            .filter_map(|id| Some((id, self.calls.get(id)?, self.answers.solutions(id)?)))
            .map(|(id, call, solutions)| {
                let text = solutions_text(solutions)?;
                let endpoint = self.endpoint(id)?.to_owned();
                Ok((endpoint, call.start, call.pattern.clone(), text))
            })
            .collect()
    }

    /// The whole query, which reads the answers instead of asking.
    pub(super) fn answered_query(&self) -> Result<(Question, &'static str)> {
        let Algebra::Query(query) = &self.algebra else {
            return Err(invalid("An update has no result"));
        };
        let kind = if matches!(query.as_ref(), Query::Describe { .. }) {
            "DESCRIBE"
        } else {
            "CONSTRUCT"
        };
        Ok((
            Question::new(query.as_ref().clone(), &self.scope, &self.answers),
            kind,
        ))
    }

    /// The update, which reads the answers instead of asking.
    pub(super) fn answered_update(&self) -> Result<ServiceUpdate> {
        let Algebra::Update(update) = &self.algebra else {
            return Err(invalid("A query changes nothing"));
        };
        Ok(ServiceUpdate {
            update: update.clone(),
            scope: self.scope.clone(),
            answers: self.answers.clone(),
            asked: self.asked.clone(),
        })
    }
}

/// An update whose services have their answers.
pub(in crate::store) struct ServiceUpdate {
    update: Update,
    scope: Scope,
    answers: Answers,
    asked: Vec<Asked>,
}

impl ServiceUpdate {
    /// Whether the services got every value that the transaction would give them now.
    pub(in crate::store) fn is_current(
        &self,
        transaction: &Transaction<'_>,
        functions: &Functions,
    ) -> Result<bool> {
        for asked in &self.asked {
            let query = asked.question.clone().prepare(functions.clone());
            let rows = rows(query.on_transaction(transaction).execute()?)?;
            if !rows.iter().all(|row| asked.rows.contains(row)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Run the operations of a range.
    pub(in crate::store) fn execute(
        self,
        transaction: &mut Transaction<'_>,
        range: std::ops::Range<usize>,
        functions: Functions,
    ) -> Result<()> {
        if range.start > range.end || range.end > self.update.operations.len() {
            return Err(invalid("No such operations in the update"));
        }
        let mut evaluator = functions
            .evaluator()
            .with_default_service_handler(self.answers);
        if self.scope.bindings.is_some() {
            evaluator = evaluator.with_rdflib_query_context();
        }
        let mut update = evaluator.for_update(self.update);
        if let Some(bindings) = self.scope.bindings {
            update = update.with_initial_bindings(bindings);
        }
        if self.scope.union {
            update = update.with_default_graph_as_union();
        } else if let Some(graph) = self.scope.graph {
            update = update.with_default_graph(graph);
        }
        update
            .select_operations(range)
            .on_transaction(transaction)
            .execute()
            .map_err(runtime)
    }
}

/// Put the shape of the answers in the place of a service's pattern.
fn replace(pattern: &mut GraphPattern, id: &str, shape: &GraphPattern) {
    pattern.for_each_service(&mut |name, inner, silent| {
        if matches!(name, NamedNodePattern::NamedNode(name) if name.as_str() == id) {
            *inner = shape.clone();
            // The answers of a failed `SILENT` service are already in its table.
            *silent = false;
        }
    });
}

/// Refuse a pattern that the engine would evaluate as if each endpoint had failed.
fn refuse(pattern: &GraphPattern) -> Result<()> {
    if pattern.any(false, &|node| {
        matches!(node, Node::Pattern(GraphPattern::Service { .. }))
    }) {
        return Err(Error::Unsupported(
            "SERVICE outside the queries and updates of Graph and Dataset".into(),
        ));
    }
    Ok(())
}

/// Refuse a query with `SERVICE`, for callers that send no requests.
pub(in crate::store) fn refuse_query(query: &Query) -> Result<()> {
    let (Query::Select { pattern, .. }
    | Query::Construct { pattern, .. }
    | Query::Describe { pattern, .. }
    | Query::Ask { pattern, .. }) = query;
    refuse(pattern)
}

/// Refuse updates with `SERVICE`, for callers that send no requests.
pub(in crate::store) fn refuse_operations(operations: &[GraphUpdateOperation]) -> Result<()> {
    operations.iter().try_for_each(|operation| match operation {
        GraphUpdateOperation::DeleteInsert { pattern, .. } => refuse(pattern),
        _ => Ok(()),
    })
}
