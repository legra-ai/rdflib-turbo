//! The requests for one `SERVICE`, and the check of their answers.

use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;

use oxigraph::model::vocab::xsd;
use oxigraph::model::{Literal, Term, Triple, Variable};
use spargebra::ServiceCall;

use super::answer::{self, Table};
use super::pattern::PatternExt;
use super::site::Site;
use crate::Result;
use crate::store::operations::{invalid, runtime};

/// The values that one request sends.
const BATCH: usize = 100;

/// All requests for one `SERVICE`.
pub(super) struct Round {
    pub site: Site,
    call: ServiceCall,
    /// The variables that each solution on our side and each answer binds.
    keys: Vec<Variable>,
    /// Their values on our side, each once. `None` if every answer may matter.
    values: Option<Values>,
    /// The variables of an answer.
    variables: Vec<Variable>,
    requests: Vec<Option<Range<usize>>>,
    rows: Vec<Vec<Option<Term>>>,
}

/// Different values as SPARQL endpoints see them.
#[derive(Default)]
struct Values {
    distinct: Vec<Vec<Term>>,
    /// The place of a value in `distinct`, and how our own terms write it.
    written: HashMap<Vec<Term>, (usize, Vec<Vec<Term>>)>,
}

impl Values {
    fn new(rows: Vec<Vec<Term>>) -> Self {
        let mut values = Self::default();
        for row in rows {
            // A blank node of ours is never a node of an answer.
            if row.iter().any(has_blank_node) {
                continue;
            }
            let value = row.iter().map(common_form).collect::<Vec<_>>();
            let next = values.distinct.len();
            let (_, written) = values.written.entry(value.clone()).or_insert_with(|| {
                values.distinct.push(value);
                (next, Vec::new())
            });
            written.push(row);
        }
        values
    }
}

fn has_blank_node(term: &Term) -> bool {
    match term {
        Term::BlankNode(_) => true,
        Term::Triple(triple) => triple.subject.is_blank_node() || has_blank_node(&triple.object),
        _ => false,
    }
}

/// The store keeps `"a"` and `"a"^^xsd:string` apart, and the case of language tags.
/// To an endpoint they are the same term.
fn common_form(term: &Term) -> Term {
    match term {
        Term::Literal(literal) if literal.datatype() == xsd::STRING => {
            Literal::new_simple_literal(literal.value()).into()
        }
        Term::Literal(literal) if literal.language().is_some() && literal.direction().is_none() => {
            Literal::new_language_tagged_literal_unchecked(
                literal.value(),
                literal.language().unwrap_or_default().to_ascii_lowercase(),
            )
            .into()
        }
        Term::Triple(triple) => Term::Triple(Box::new(Triple {
            subject: triple.subject.clone(),
            predicate: triple.predicate.clone(),
            object: common_form(&triple.object),
        })),
        term => term.clone(),
    }
}

impl Round {
    /// Plan the requests. `rows` has the values of the keys, or `None` if every answer
    /// may matter.
    pub(super) fn new(site: Site, call: ServiceCall, rows: Option<Vec<Vec<Term>>>) -> Self {
        let keys = site.keys();
        let wanted = rows.as_ref().is_none_or(|rows| !rows.is_empty());
        let values = (!keys.is_empty()).then(|| Values::new(rows.unwrap_or_default()));
        let mut variables = Vec::new();
        site.inner.on_in_scope_variable(|variable| {
            if !variables.contains(variable) {
                variables.push(variable.clone());
            }
        });
        let count = values.as_ref().map(|values| values.distinct.len());
        let requests = match count {
            _ if !wanted => Vec::new(),
            None => vec![None],
            // Each request evaluates the pattern again. If that may give something else
            // each time, all solutions must come from one evaluation.
            Some(count) if count > BATCH && site.inner.varies() => vec![None],
            Some(count) => (0..count)
                .step_by(BATCH)
                .map(|start| Some(start..count.min(start + BATCH)))
                .collect(),
        };
        Self {
            site,
            call,
            keys,
            values,
            variables,
            requests,
            rows: Vec::new(),
        }
    }

    pub(super) fn silent(&self) -> bool {
        self.call.silent
    }

    pub(super) fn requests(&self) -> usize {
        self.requests.len()
    }

    /// The query of one request.
    pub(super) fn query(&self, request: usize) -> Result<String> {
        let batch = self
            .requests
            .get(request)
            .ok_or_else(|| invalid("No such request"))?;
        let mut query = format!("{}SELECT * WHERE {}", self.call.prologue, self.call.pattern);
        if let (Some(batch), Some(values)) = (batch, &self.values) {
            self.write_values(&mut query, &values.distinct[batch.clone()])
                .map_err(runtime)?;
        }
        Ok(query)
    }

    fn write_values(&self, query: &mut String, values: &[Vec<Term>]) -> std::fmt::Result {
        query.push_str("\nVALUES (");
        for key in &self.keys {
            write!(query, " {key}")?;
        }
        query.push_str(" ) {\n");
        for value in values {
            query.push('(');
            for term in value {
                write!(query, " {term}")?;
            }
            query.push_str(" )\n");
        }
        query.push('}');
        Ok(())
    }

    /// Add an answer. An endpoint that ignores `VALUES` sends rows that belong to other
    /// requests or to none: they are dropped.
    pub(super) fn answer(&mut self, request: usize, source: &[u8]) -> Result<()> {
        let batch = self
            .requests
            .get(request)
            .ok_or_else(|| invalid("No such request"))?;
        let rows = answer::read(source, &self.variables)?;
        let Some(values) = &self.values else {
            self.rows.extend(rows);
            return Ok(());
        };
        let columns = self
            .keys
            .iter()
            .filter_map(|key| self.variables.iter().position(|variable| variable == key))
            .collect::<Vec<_>>();
        for row in rows {
            let mut value = Vec::with_capacity(columns.len());
            for (key, column) in self.keys.iter().zip(&columns) {
                let term = row[*column].as_ref().ok_or_else(|| {
                    runtime(format!(
                        "The answer has a solution without a value for {key}"
                    ))
                })?;
                value.push(common_form(term));
            }
            let Some((place, written)) = values.written.get(&value) else {
                continue;
            };
            if batch.as_ref().is_some_and(|batch| !batch.contains(place)) {
                continue;
            }
            for terms in written {
                let mut row = row.clone();
                for (column, term) in columns.iter().zip(terms) {
                    row[*column] = Some(term.clone());
                }
                self.rows.push(row);
            }
        }
        Ok(())
    }

    pub(super) fn into_table(self) -> (String, Table) {
        (self.site.id, Table::new(self.variables, self.rows))
    }
}
