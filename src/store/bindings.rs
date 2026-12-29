//! Typed query parameters never become interpolated SPARQL source text.

use std::collections::BTreeMap;

use oxigraph::model::{Term, Variable};
use oxigraph::sparql::PreparedSparqlQuery;

use super::operations::invalid;
use super::pattern::InputTerm;
use crate::Result;

const EXISTS: &[u8] = b"EXISTS";

/// The given values, and with them the order in which a query is evaluated.
///
/// SPARQL's own order and the optimizer apply to a query without a given value and
/// without EXISTS. SPARQL 1.1 leaves open what a subquery, BIND, VALUES or MINUS in EXISTS
/// sees of the outer row; there the answers are those of RDFLib, which follow from its order.
pub(super) struct InitialBindings {
    // bounded: parameters supplied for this one query, never stored RDF rows.
    values: Option<BTreeMap<String, Option<InputTerm>>>,
}

impl InitialBindings {
    pub(super) fn parse(source: Option<&str>, query: &str) -> Result<Self> {
        let values: Option<BTreeMap<String, Option<InputTerm>>> = source
            .map(serde_json::from_str)
            .transpose()
            .map_err(invalid)?;
        let values = values.filter(|values| values.values().any(Option::is_some));
        // The word in a comment or a text costs only the optimizer, never a row.
        let has_exists = query
            .as_bytes()
            .windows(EXISTS.len())
            .any(|word| word.eq_ignore_ascii_case(EXISTS));
        Ok(Self {
            values: values.or_else(|| has_exists.then(BTreeMap::new)),
        })
    }

    pub(super) fn use_rdflib_order(&self) -> bool {
        self.values.is_some()
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .flat_map(|values| values.keys().map(String::as_str))
    }

    /// The variables with a given value, which the text may use anywhere.
    pub(super) fn variables(&self) -> impl Iterator<Item = Variable> {
        self.values
            .iter()
            .flatten()
            .filter(|(_, value)| value.is_some())
            .map(|(name, _)| Variable::new_unchecked(name))
    }

    pub(super) fn decode(self) -> Result<Vec<(Variable, Term)>> {
        self.values
            .into_iter()
            .flatten()
            .filter_map(|(variable, term)| {
                term.map(|term| {
                    term.term()
                        .map(|term| (Variable::new_unchecked(variable), term))
                })
            })
            .collect()
    }

    pub(super) fn apply(self, query: PreparedSparqlQuery) -> Result<PreparedSparqlQuery> {
        Ok(query.with_initial_bindings(self.decode()?))
    }
}
