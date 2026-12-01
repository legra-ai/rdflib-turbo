use std::fmt;

use oxrdf::{NamedOrBlankNode, Term, Triple};
use rdf_structural_model::{GeneralizedTerm, GeneralizedTriple};

use crate::{BridgeError, Budget, ExactExtension, ModelTerm, TermBridge, View};

/// A borrowed native triple. Its lifetime prevents outliving the source;
/// children are projected lazily with the same scope and nesting budget.
#[derive(Clone, Copy)]
pub struct Nested<'a> {
    bridge: &'a TermBridge<'a>,
    triple: &'a Triple,
    depth: usize,
}

impl fmt::Debug for Nested<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Nested")
            .field("depth", &self.depth)
            .finish_non_exhaustive()
    }
}

impl<'a> Nested<'a> {
    pub(super) const fn new(bridge: &'a TermBridge<'a>, triple: &'a Triple, depth: usize) -> Self {
        Self {
            bridge,
            triple,
            depth,
        }
    }
    /// Project the native subject without allocating.
    pub fn subject(self) -> Result<View<'a>, BridgeError> {
        self.bridge
            .project(self.triple.subject.as_ref().into(), self.depth)
    }
    /// Project the native predicate without allocating.
    pub fn predicate(self) -> Result<View<'a>, BridgeError> {
        self.bridge
            .project(self.triple.predicate.as_ref().into(), self.depth)
    }
    /// Project the object, checking the limit before descending another level.
    pub fn object(self) -> Result<View<'a>, BridgeError> {
        self.bridge.project(self.triple.object.as_ref(), self.depth)
    }
}

impl TermBridge<'_> {
    pub(super) fn own_triple(
        &self,
        nested: Nested<'_>,
        budget: &mut Budget,
    ) -> Result<ModelTerm, BridgeError> {
        Ok(GeneralizedTerm::Triple(Box::new(GeneralizedTriple::new(
            self.own(nested.triple.subject.as_ref().into(), nested.depth, budget)?,
            self.own(
                nested.triple.predicate.as_ref().into(),
                nested.depth,
                budget,
            )?,
            self.own(nested.triple.object.as_ref(), nested.depth, budget)?,
        ))))
    }

    pub(super) fn encode_triple(
        &self,
        triple: &GeneralizedTriple<String, ExactExtension<String>>,
        depth: usize,
        budget: &mut Budget,
    ) -> Result<Term, BridgeError> {
        // Inspect categories before encoding: never silently narrow generalized
        // literals/triples in positions unsupported by the native triple type.
        if !matches!(
            triple.subject(),
            GeneralizedTerm::Iri(_) | GeneralizedTerm::BlankNode(_)
        ) || !matches!(triple.predicate(), GeneralizedTerm::Iri(_))
        {
            return Err(BridgeError::UnsupportedNestedPosition);
        }
        let subject = match self.encode(triple.subject(), depth, budget)? {
            Term::NamedNode(iri) => NamedOrBlankNode::NamedNode(iri),
            Term::BlankNode(blank) => NamedOrBlankNode::BlankNode(blank),
            _ => unreachable!("category checked above"),
        };
        let Term::NamedNode(predicate) = self.encode(triple.predicate(), depth, budget)? else {
            unreachable!("category checked above")
        };
        Ok(Term::Triple(Box::new(Triple::new(
            subject,
            predicate,
            self.encode(triple.object(), depth, budget)?,
        ))))
    }
}
