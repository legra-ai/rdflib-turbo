//! Compact term records that carry SHACL report graphs across the Python boundary.
use std::collections::HashMap;

use oxigraph::model::{Dataset, GraphNameRef, SpelledTerm, TermRef};

use crate::{Error, Result};

pub(super) type Record = (u8, String, Option<String>, Option<String>);
pub(super) type QuadRecord = (usize, usize, usize, Option<usize>);
pub(super) type Batch = (Vec<Record>, Vec<QuadRecord>);
pub(crate) type Output = (bool, Batch, String, Vec<String>);

#[derive(Default)]
pub(super) struct ReportTerms<'a> {
    records: Vec<Record>,
    indices: HashMap<SpelledTerm<TermRef<'a>>, usize>,
}

impl<'a> ReportTerms<'a> {
    pub(super) fn encode(data: &'a Dataset) -> Result<Batch> {
        let mut terms = Self::default();
        let quads = data
            .iter()
            .map(|quad| {
                let subject = terms.intern(quad.subject.into())?;
                let predicate = terms.intern(quad.predicate.into())?;
                let object = terms.intern(quad.object)?;
                let graph = match quad.graph_name {
                    GraphNameRef::DefaultGraph => None,
                    GraphNameRef::NamedNode(node) => Some(terms.intern(node.into())?),
                    GraphNameRef::BlankNode(node) => Some(terms.intern(node.into())?),
                };
                Ok((subject, predicate, object, graph))
            })
            .collect::<Result<_>>()?;
        Ok((terms.records, quads))
    }

    fn intern(&mut self, term: TermRef<'a>) -> Result<usize> {
        if let Some(&index) = self.indices.get(&SpelledTerm(term)) {
            return Ok(index);
        }
        let record = match term {
            // Report records are RDF 1.1 tuples (ADR 0086); never drop RDF 1.2 structure.
            TermRef::Literal(literal) if literal.direction().is_some() => {
                return Err(Error::Unrepresentable(
                    "SHACL report records cannot carry RDF 1.2 directional literals".into(),
                ));
            }
            TermRef::Triple(_) => {
                return Err(Error::Unrepresentable(
                    "SHACL report records cannot carry RDF 1.2 triple terms".into(),
                ));
            }
            TermRef::NamedNode(node) => (0, node.as_str().to_owned(), None, None),
            TermRef::BlankNode(node) => (1, node.as_str().to_owned(), None, None),
            TermRef::Literal(literal) => (
                2,
                literal.value().to_owned(),
                (literal.language_tag().is_none() && literal.has_explicit_datatype())
                    .then(|| literal.datatype().as_str().to_owned()),
                literal.language_tag().map(|tag| tag.text().to_owned()),
            ),
        };
        let index = self.records.len();
        self.records.push(record);
        self.indices.insert(SpelledTerm(term), index);
        Ok(index)
    }
}

#[cfg(test)]
#[path = "report_terms_tests.rs"]
mod tests;
