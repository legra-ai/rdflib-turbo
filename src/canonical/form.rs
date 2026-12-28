//! Canonical N-Quads built from the stored terms, never from normalized values.
use std::fmt::Display;

use oxigraph::model::vocab::xsd;
use oxigraph::model::{
    BlankNode, Dataset, GeneralizedQuad, GraphName, Literal, NamedOrBlankNode, Quad, QuadRef, Term,
    TermRef, Triple,
};
use oxigraph::store::Store;

use super::request::{CanonicalRequest, CanonicalScope, TermIdentity};
use crate::rdf12::Nesting;
use crate::{Error, Result};

/// The selected quads of one canonicalization, before blank-node labelling.
pub(crate) struct CanonicalForm {
    // bounded: RDFC-1.0 labels blank nodes from the whole input and sorts the
    // whole output, so the selected scope is necessarily held once.
    dataset: Dataset,
    /// The same quads with language tags in lower case, when a tag has a capital.
    /// Labels and text come from it, so that equal graphs give the same document.
    folded: Option<Dataset>,
}

impl CanonicalForm {
    /// Collects the selected quads, rejecting generalized statements.
    pub(crate) fn collect<E: Display>(
        quads: impl IntoIterator<Item = std::result::Result<GeneralizedQuad, E>>,
        scope: &CanonicalScope,
        identity: TermIdentity,
    ) -> Result<Self> {
        let mut dataset = Dataset::new();
        let mut has_capitals = false;
        for quad in quads {
            let quad = quad.map_err(|error| Error::Runtime(error.to_string()))?;
            let mut quad = Quad::try_from(quad).map_err(|_| {
                Error::Invalid(
                    "RDFC-1.0 canonicalization requires RDF statements; \
                     generalized subjects, predicates or graph names are unsupported"
                        .into(),
                )
            })?;
            // Recursion below is bounded by the shared triple-term nesting limit.
            Nesting::check_quad(quad.as_ref())?;
            if !scope.keeps_graph_names() {
                quad.graph_name = GraphName::DefaultGraph;
            }
            if identity == TermIdentity::Rdf11 {
                quad.object = rdf11_term(quad.object);
            }
            has_capitals |= has_capital_tag(quad.object.as_ref());
            dataset.insert(&quad);
        }
        let folded = has_capitals.then(|| {
            dataset
                .iter()
                .map(|quad| {
                    let mut quad = quad.into_owned();
                    quad.object = lower_case_tags(quad.object);
                    quad
                })
                .collect()
        });
        Ok(Self { dataset, folded })
    }

    /// Labels blank nodes within the request's work budget and renders the
    /// sorted canonical N-Quads document.
    pub(crate) fn render(&self, request: CanonicalRequest) -> Result<String> {
        // bounded: one line per selected quad; the document itself is the output.
        let mut lines = self
            .relabeled(self.folded(), request)?
            .map(|quad| format!("{quad} .\n"))
            .collect::<Vec<_>>();
        lines.sort_unstable();
        Ok(lines.concat())
    }

    /// A new memory store holding the canonically relabelled quads.
    pub(crate) fn store(&self, request: CanonicalRequest) -> Result<Store> {
        let quads = self.relabeled(&self.dataset, request)?;
        let store = Store::new().map_err(runtime)?;
        let mut output = store.start_transaction().map_err(runtime)?;
        for quad in quads {
            output.insert(&quad);
        }
        output.commit().map_err(runtime)?;
        Ok(store)
    }

    fn folded(&self) -> &Dataset {
        self.folded.as_ref().unwrap_or(&self.dataset)
    }

    /// The quads of `dataset`, one of the two forms, with the canonical labels.
    fn relabeled<'a>(
        &'a self,
        dataset: &'a Dataset,
        request: CanonicalRequest,
    ) -> Result<impl Iterator<Item = Quad> + use<'a>> {
        let labels = self
            .folded()
            .canonicalize_blank_nodes_within(request.algorithm(), request.budget())
            .map_err(Error::CanonicalBudget)?;
        let relabel = move |node: BlankNode| -> BlankNode {
            labels
                .get(&node.as_ref())
                .cloned()
                .unwrap_or_else(|| unreachable!("RDFC-1.0 labels every blank node of its input"))
        };
        Ok(dataset.iter().map(move |quad| relabel_quad(quad, &relabel)))
    }
}

fn runtime(error: impl Display) -> Error {
    Error::Runtime(error.to_string())
}

fn rdf11_term(term: Term) -> Term {
    match term {
        Term::Literal(literal)
            if literal.datatype() == xsd::STRING && literal.language_tag().is_none() =>
        {
            Literal::new_simple_literal(literal.value()).into()
        }
        Term::Triple(triple) => {
            let Triple {
                subject,
                predicate,
                object,
            } = *triple;
            Triple::new(subject, predicate, rdf11_term(object)).into()
        }
        other => other,
    }
}

fn has_capital_tag(term: TermRef<'_>) -> bool {
    match term {
        TermRef::Literal(literal) => literal
            .language_tag()
            .is_some_and(|tag| tag.text().bytes().any(|byte| byte.is_ascii_uppercase())),
        TermRef::Triple(triple) => has_capital_tag(triple.object.as_ref()),
        _ => false,
    }
}

fn lower_case_tags(term: Term) -> Term {
    match term {
        Term::Literal(literal) => {
            let Some(tag) = literal.language_tag() else {
                return literal.into();
            };
            let (value, tag) = (literal.value(), tag.text().to_ascii_lowercase());
            match literal.direction() {
                Some(direction) => Literal::new_directional_language_tagged_literal_unchecked(
                    value, tag, direction,
                ),
                None => Literal::new_language_tagged_literal_unchecked(value, tag),
            }
            .into()
        }
        Term::Triple(triple) => {
            let Triple {
                subject,
                predicate,
                object,
            } = *triple;
            Triple::new(subject, predicate, lower_case_tags(object)).into()
        }
        other => other,
    }
}

fn relabel_quad(quad: QuadRef<'_>, relabel: &impl Fn(BlankNode) -> BlankNode) -> Quad {
    let subject = match quad.subject.into_owned() {
        NamedOrBlankNode::BlankNode(node) => relabel(node).into(),
        other => other,
    };
    let object = relabel_term(quad.object.into_owned(), relabel);
    let graph_name = match quad.graph_name.into_owned() {
        GraphName::BlankNode(node) => relabel(node).into(),
        other => other,
    };
    Quad::new(subject, quad.predicate.into_owned(), object, graph_name)
}

/// Relabels a term, including blank nodes nested inside triple terms.
fn relabel_term(term: Term, relabel: &impl Fn(BlankNode) -> BlankNode) -> Term {
    match term {
        Term::BlankNode(node) => relabel(node).into(),
        Term::Triple(triple) => {
            let Triple {
                subject,
                predicate,
                object,
            } = *triple;
            let subject = match subject {
                NamedOrBlankNode::BlankNode(node) => relabel(node).into(),
                other => other,
            };
            Triple::new(subject, predicate, relabel_term(object, relabel)).into()
        }
        other => other,
    }
}
