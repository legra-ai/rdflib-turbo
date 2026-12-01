use oxrdf::{GeneralizedQuad, GeneralizedQuadRef, GraphName, GraphNameRef, Term};
use rdf_structural_model::{
    GeneralizedGraphName, GeneralizedTerm, GeneralizedTriple, GraphName as ModelGraph,
};

use crate::{BridgeError, Budget, ExactExtension, TermBridge, View};

/// One owned generalized quad in the shared exact profile.
pub type ModelQuad = rdf_structural_model::GeneralizedQuad<String, ExactExtension<String>>;

/// Borrowed fields of one quad, retaining generalized statement positions and
/// the backend's separate standard graph-name domain.
#[derive(Debug)]
pub struct QuadView<'a> {
    /// Generalized subject.
    pub subject: View<'a>,
    /// Generalized predicate.
    pub predicate: View<'a>,
    /// Object.
    pub object: View<'a>,
    /// Default, IRI or scoped blank graph name.
    pub graph: ModelGraph<&'a str>,
}

impl TermBridge<'_> {
    /// Project all four quad positions without copying lexical payloads.
    pub fn quad_view<'a>(
        &'a self,
        quad: GeneralizedQuadRef<'a>,
    ) -> Result<QuadView<'a>, BridgeError> {
        let graph = match quad.graph_name {
            GraphNameRef::DefaultGraph => ModelGraph::Default,
            GraphNameRef::NamedNode(iri) => ModelGraph::Iri(Self::iri(iri.as_str())?),
            GraphNameRef::BlankNode(blank) => {
                ModelGraph::BlankNode(rdf_structural_model::BlankNodeId::try_new(
                    Self::iri(self.scope.as_str())?,
                    blank.as_str(),
                )?)
            }
        };
        Ok(QuadView {
            subject: self.view(quad.subject)?,
            predicate: self.view(quad.predicate)?,
            object: self.view(quad.object)?,
            graph,
        })
    }

    /// Copy one generalized quad with a single aggregate copied-text budget.
    pub fn quad_to_model(&self, quad: GeneralizedQuadRef<'_>) -> Result<ModelQuad, BridgeError> {
        let budget = &mut Budget(self.limits.bytes);
        let subject = self.own(quad.subject, 0, budget)?;
        let predicate = self.own(quad.predicate, 0, budget)?;
        let object = self.own(quad.object, 0, budget)?;
        let graph = match quad.graph_name {
            GraphNameRef::DefaultGraph => GeneralizedGraphName::Default,
            GraphNameRef::NamedNode(iri) => {
                GeneralizedGraphName::Term(self.own(iri.into(), 0, budget)?)
            }
            GraphNameRef::BlankNode(blank) => {
                GeneralizedGraphName::Term(self.own(blank.into(), 0, budget)?)
            }
        };
        Ok(ModelQuad::new(
            GeneralizedTriple::new(subject, predicate, object),
            graph,
        ))
    }

    /// Encode one quad without narrowing generalized statement positions.
    /// Unsupported graph names and foreign graph blank scopes fail explicitly.
    pub fn quad_to_native(&self, quad: &ModelQuad) -> Result<GeneralizedQuad, BridgeError> {
        let budget = &mut Budget(self.limits.bytes);
        let graph = match quad.graph() {
            GeneralizedGraphName::Default => GraphName::DefaultGraph,
            GeneralizedGraphName::Term(term) => {
                if !matches!(
                    term,
                    GeneralizedTerm::Iri(_) | GeneralizedTerm::BlankNode(_)
                ) {
                    return Err(BridgeError::UnsupportedGraphName);
                }
                match self.encode(term, 0, budget)? {
                    Term::NamedNode(iri) => GraphName::NamedNode(iri),
                    Term::BlankNode(blank) => GraphName::BlankNode(blank),
                    _ => unreachable!("graph category checked above"),
                }
            }
        };
        Ok(GeneralizedQuad::new(
            self.encode(quad.triple().subject(), 0, budget)?,
            self.encode(quad.triple().predicate(), 0, budget)?,
            self.encode(quad.triple().object(), 0, budget)?,
            graph,
        ))
    }
}
