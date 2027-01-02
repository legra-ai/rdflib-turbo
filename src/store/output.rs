use std::collections::BTreeMap;
use std::sync::Arc;

use oxigraph::model::{GraphName, Quad, Term};
use oxigraph::sparql::{
    PreparedSparqlQuery, QueryResults, QuerySolutionIter, QueryTripleIter, SparqlEvaluator,
};
use oxigraph::store::{GeneralizedQuadIter, LexicalTerm, StorageError, Store};
use pyo3::prelude::*;
use serde::Serialize;
use turbo_rdf_io::{DocumentWriter, RdfSyntax};

use super::NativeStore;
use super::operations::{invalid, runtime};
use crate::rdf12::{JsonTerm, LexicalTermExt};
use crate::{Error, Result};

pub(super) fn prepare_query(
    source: &str,
    union: bool,
    rdflib_context: bool,
    evaluator: SparqlEvaluator,
) -> Result<(PreparedSparqlQuery, &'static str)> {
    let parser = spargebra::SparqlParser::new();
    let parser = if rdflib_context {
        parser.with_rdflib_query_context()
    } else {
        parser
    };
    let parsed = parser.parse_query(source).map_err(invalid)?;
    if super::service::asks(&parsed) {
        return Err(if rdflib_context {
            Error::AsksServices
        } else {
            Error::Unsupported(
                "SERVICE outside the queries and updates of Graph and Dataset".into(),
            )
        });
    }
    let kind = if matches!(parsed, spargebra::Query::Describe { .. }) {
        "DESCRIBE"
    } else {
        "CONSTRUCT"
    };
    let mut query = evaluator.for_query(parsed);
    if union && query.dataset().is_default_dataset() {
        query.dataset_mut().set_default_graph_as_union();
    }
    Ok((query, kind))
}

/// The kind of answer for a query of a graph that first has to ask its services.
pub(super) const SERVICE: &str = "SERVICE";

/// The answer of an implicit transaction, or that kind.
pub(super) fn or_service(answer: Result<Answer>) -> Result<Answer> {
    match answer {
        Err(Error::AsksServices) => Ok((SERVICE.into(), PythonOutput::Text(String::new()))),
        answer => answer,
    }
}

#[derive(Serialize)]
struct Solutions {
    variables: Vec<String>,
    rows: Vec<BTreeMap<String, OwnedTermOutput>>,
}

// A query explicitly requests materialized output, never a copy of the base store.
pub(super) struct OwnedTermOutput(Term);

impl Serialize for OwnedTermOutput {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        JsonTerm::from(&self.0).serialize(serializer)
    }
}

impl From<&Term> for OwnedTermOutput {
    fn from(term: &Term) -> Self {
        Self(term.clone())
    }
}

/// What a query gives.
pub(crate) enum QueryOutput {
    /// The answer of an ASK, or the rows of a SELECT in JSON.
    Text(String),
    /// The statements of a CONSTRUCT or DESCRIBE, with exactly the terms of the data. As
    /// text they would lose the names of blank nodes, and not every name that RDFLib
    /// accepts can be read back, such as a relative one.
    Graph(Store),
}

/// The kind of a query and what it gives, as Python gets them.
pub(crate) type Answer = (String, PythonOutput);

/// [`QueryOutput`] for Python.
#[derive(IntoPyObject)]
pub(crate) enum PythonOutput {
    Text(String),
    Graph(NativeStore),
}

#[cfg(test)]
impl PythonOutput {
    pub(crate) fn text(&self) -> &str {
        let Self::Text(text) = self else {
            panic!("a graph is no text");
        };
        text
    }
}

impl QueryOutput {
    fn graph(triples: QueryTripleIter<'_>) -> Result<Self> {
        let store = Store::new().map_err(runtime)?;
        let mut output = store.start_transaction().map_err(runtime)?;
        for triple in triples {
            output.insert(&triple?.in_graph(GraphName::DefaultGraph));
        }
        output.commit().map_err(runtime)?;
        Ok(Self::Graph(store))
    }

    /// For Python, where a graph follows the same policy as the store that was asked.
    pub(crate) fn into_python(self, policy: Arc<crate::conformance::Policy>) -> PythonOutput {
        match self {
            Self::Text(text) => PythonOutput::Text(text),
            Self::Graph(store) => {
                PythonOutput::Graph(NativeStore::from_store_with_policy(store, policy))
            }
        }
    }
}

/// The solutions of a query as JSON.
pub(super) fn solutions_text(solutions: QuerySolutionIter<'_>) -> Result<String> {
    let mut output = Solutions {
        variables: solutions
            .variables()
            .iter()
            .map(|v| v.as_str().into())
            .collect(),
        rows: Vec::new(),
    };
    for solution in solutions {
        let solution = solution?;
        output.rows.push(
            solution
                .iter()
                .map(|(variable, term)| (variable.as_str().into(), term.into()))
                .collect(),
        );
    }
    serde_json::to_string(&output).map_err(runtime)
}

pub(crate) fn query_output(
    results: QueryResults<'_>,
    graph_kind: &str,
) -> Result<(String, QueryOutput)> {
    match results {
        QueryResults::Boolean(value) => Ok(("ASK".into(), QueryOutput::Text(value.to_string()))),
        QueryResults::Solutions(solutions) => Ok((
            "SELECT".into(),
            QueryOutput::Text(solutions_text(solutions)?),
        )),
        QueryResults::Graph(triples) => Ok((graph_kind.into(), QueryOutput::graph(triples)?)),
    }
}

pub(super) fn dump(
    quads: impl Iterator<Item = std::result::Result<Quad, StorageError>>,
    format: RdfSyntax,
) -> Result<String> {
    let mut writer = DocumentWriter::new(format);
    for quad in quads {
        writer.write(&quad.map_err(runtime)?).map_err(invalid)?;
    }
    writer.finish().map_err(runtime)
}

/// The first literal with a base direction and the first triple term of some statements,
/// as RDF 1.2 text.
pub(super) type Rdf12Terms = (Option<String>, Option<String>);

pub(super) fn rdf12_terms(quads: GeneralizedQuadIter<'_>) -> Result<Rdf12Terms> {
    let mut found = (None, None);
    for row in quads.project_lexical(false, false, true) {
        let [_, _, Some(object)] = row.map_err(runtime)? else {
            continue;
        };
        let first = match &object {
            LexicalTerm::Triple(_) => &mut found.1,
            LexicalTerm::Literal {
                direction: Some(_), ..
            } => &mut found.0,
            _ => continue,
        };
        if first.is_none() {
            *first = Some(object.to_term().map_err(invalid)?.to_string());
        }
        if found.0.is_some() && found.1.is_some() {
            break;
        }
    }
    Ok(found)
}

pub(super) use super::nt_format::{GraphNtOutput, dump_graph_nt};

#[cfg(test)]
mod nt_serialization_tests {
    use super::*;
    use oxigraph::model::{BlankNode, GeneralizedQuad, Literal, NamedNode};

    #[test]
    fn generalized_subject_and_predicate_use_reference_n3_roles() {
        let terms: [Term; 3] = [
            NamedNode::new("urn:node").unwrap().into(),
            BlankNode::new("node").unwrap().into(),
            Literal::new_simple_literal("line\nend").into(),
        ];
        for subject in &terms {
            for predicate in &terms {
                let store = Store::new().unwrap();
                store
                    .insert_generalized(&GeneralizedQuad::new(
                        subject.clone(),
                        predicate.clone(),
                        Literal::new_simple_literal("object"),
                        GraphName::DefaultGraph,
                    ))
                    .unwrap();
                let output =
                    dump_graph_nt(store.generalized_quads_for_pattern(None, None, None, None));
                assert!(
                    matches!(output, Ok(GraphNtOutput::Document(_))),
                    "All RDFLib-accepted subject/predicate roles must serialize"
                );
            }
        }
    }

    #[test]
    fn selected_physical_graph_keeps_exact_literal_and_blank_identity() {
        for graph in [
            GraphName::DefaultGraph,
            NamedNode::new("urn:selected").unwrap().into(),
            BlankNode::new("selected").unwrap().into(),
        ] {
            let store = Store::new().unwrap();
            let subject = BlankNode::new("subject-id").unwrap();
            let predicate = NamedNode::new("urn:p").unwrap();
            let values = [
                Literal::new_simple_literal("same"),
                Literal::new_typed_literal(
                    "same",
                    NamedNode::new("http://www.w3.org/2001/XMLSchema#string").unwrap(),
                ),
                Literal::new_language_tagged_literal("texte", "fr").unwrap(),
                Literal::new_simple_literal("漢字🌍\n\t\r\\\"".repeat(512)),
            ];
            for value in &values {
                store
                    .insert(&Quad::new(
                        subject.clone(),
                        predicate.clone(),
                        value.clone(),
                        graph.clone(),
                    ))
                    .unwrap();
            }
            store
                .insert(&Quad::new(
                    NamedNode::new("urn:exclude").unwrap(),
                    predicate,
                    Literal::new_simple_literal("outside"),
                    NamedNode::new("urn:other").unwrap(),
                ))
                .unwrap();
            let GraphNtOutput::Document(text) = dump_graph_nt(store.generalized_quads_for_pattern(
                None,
                None,
                None,
                Some(graph.as_ref()),
            ))
            .unwrap() else {
                panic!("Valid triple terms must serialize");
            };
            assert_eq!(text.lines().count(), values.len());
            assert!(text.contains("_:subject-id"));
            assert!(text.contains("\"same\" .\n"));
            assert!(text.contains("\"same\"^^<http://www.w3.org/2001/XMLSchema#string>"));
            assert!(text.contains("\"texte\"@fr"));
            assert!(text.contains("漢字🌍"));
            assert!(!text.contains("urn:exclude"));
        }
    }

    #[test]
    fn selected_graph_writer_sees_pending_transaction_without_publication() {
        let store = Store::new().unwrap();
        let mut transaction = store.start_transaction().unwrap();
        transaction.insert(&Quad::new(
            NamedNode::new("urn:s").unwrap(),
            NamedNode::new("urn:p").unwrap(),
            Literal::new_simple_literal("pending"),
            GraphName::DefaultGraph,
        ));
        let GraphNtOutput::Document(text) =
            dump_graph_nt(transaction.generalized_quads_for_pattern(
                None,
                None,
                None,
                Some(GraphName::DefaultGraph.as_ref()),
            ))
            .unwrap()
        else {
            panic!("Valid pending triple must serialize");
        };
        assert_eq!(text, "<urn:s> <urn:p> \"pending\" .\n");
        assert!(
            matches!(dump_graph_nt(store.generalized_quads_for_pattern(None, None, None, None)).unwrap(), GraphNtOutput::Document(text) if text.is_empty())
        );
        drop(transaction);
        assert!(
            matches!(dump_graph_nt(store.generalized_quads_for_pattern(None, None, None, None)).unwrap(), GraphNtOutput::Document(text) if text.is_empty())
        );
    }
}
