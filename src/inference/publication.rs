//! Selects which derived statements one call leaves in its destination.
use oxigraph::model::*;
use oxigraph::sparql::PreparedSparqlQuery;
#[cfg(test)]
use oxigraph::sparql::QueryResults;

use super::backend::Graph;
use super::pending::Head;
use crate::{Error, Result};

/// The statements an inference call publishes.
///
/// The closure itself is always generalized (ADRs 0053 and 0054): a derivation
/// may pass through a literal subject and return to an ordinary statement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum InferenceOutput {
    /// Statements with IRI or blank-node subjects that the call did not already read.
    Ordinary,
    /// Everything the reference closure writes: literal subjects included, and
    /// literal-valued statements republished in a separate destination.
    #[default]
    Generalized,
}

impl InferenceOutput {
    pub(crate) fn parse(name: &str) -> Result<Self> {
        match name {
            "ordinary" => Ok(Self::Ordinary),
            "generalized" => Ok(Self::Generalized),
            _ => Err(Error::Invalid(format!("Unknown inference output: {name}"))),
        }
    }
}

/// A graph under inference that withdraws unpublishable statements at the end.
///
/// Later rounds read every derived statement from the destination. Only the
/// literal-subject statements this call added are remembered and withdrawn, so a
/// caller's own generalized statements stay in place.
pub(super) struct Publication<'g, G> {
    graph: &'g mut G,
    output: InferenceOutput,
    withheld: Vec<Head>,
}

impl<'g, G: Graph> Publication<'g, G> {
    pub(super) fn new(graph: &'g mut G, output: InferenceOutput) -> Self {
        Self {
            graph,
            output,
            withheld: Vec::new(),
        }
    }

    /// Withdraw the statements this output does not include.
    pub(super) fn finish(self) -> Result<()> {
        for head in &self.withheld {
            self.graph.withdraw(head.as_ref())?;
        }
        Ok(())
    }

    fn withholds(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool> {
        Ok(self.output == InferenceOutput::Ordinary
            && quad.subject.is_literal()
            && !self.graph.contains_destination(quad)?)
    }
}

impl<'g, G: Graph> Graph for Publication<'g, G> {
    fn quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, 'g, G> {
        self.graph.quads(subject, predicate, object)
    }

    #[cfg(test)]
    fn query(&self, query: PreparedSparqlQuery) -> Result<QueryResults<'_>> {
        self.graph.query(query)
    }

    fn inference_heads(
        &self,
        query: PreparedSparqlQuery,
    ) -> Result<oxigraph::sparql::QueryTripleIter<'_, GeneralizedTriple>> {
        self.graph.inference_heads(query)
    }

    fn projected_inference_heads(
        &self,
        query: PreparedSparqlQuery,
    ) -> Result<Box<dyn Iterator<Item = Result<Head>> + '_>> {
        self.graph.projected_inference_heads(query)
    }

    fn insert_head(&mut self, head: Head) -> Result<()> {
        if self.withholds(head.as_ref())? {
            self.graph.insert_borrowed(head.as_ref())?;
            self.withheld.push(head);
            return Ok(());
        }
        self.graph.insert_head(head)
    }

    /// Direct axiom insertion, which does not filter statements already read.
    fn insert(&mut self, quad: GeneralizedQuad) -> Result<()> {
        if self.output == InferenceOutput::Ordinary && self.graph.contains(quad.as_ref())? {
            return Ok(());
        }
        self.insert_head(Head::Owned(quad))
    }

    fn withdraw(&mut self, quad: GeneralizedQuadRef<'_>) -> Result<()> {
        self.graph.withdraw(quad)
    }

    fn cleanup_blank_predicates(&mut self) -> Result<()> {
        self.graph.cleanup_blank_predicates()
    }

    /// Whether direct publication would add nothing: ordinary output treats every
    /// statement the call reads as already published.
    fn contains_destination(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool> {
        match self.output {
            InferenceOutput::Ordinary => self.graph.contains(quad),
            InferenceOutput::Generalized => self.graph.contains_destination(quad),
        }
    }

    fn contains(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool> {
        self.graph.contains(quad)
    }

    fn reads(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool> {
        self.graph.reads(quad)
    }
}

#[cfg(test)]
#[path = "publication_tests.rs"]
mod tests;
