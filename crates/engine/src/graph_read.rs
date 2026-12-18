//! Borrowed indexed reads shared by dataset and transaction-backed traversal.
use oxigraph::model::*;
use oxigraph::store::{ReadSnapshot, Transaction};
use spareval::{InternalQuad, TermCow};

use crate::{Error, Result};

/// A fallible stream of stored quads, with explicit graph matching.
///
/// `None` matches every graph; `Some(DefaultGraph)` matches only the default
/// graph. Implementations preserve stored RDF terms and graph contexts. This
/// interface neither constructs a graph union nor copies the base dataset.
/// Storage owners remain responsible for exact-term encoding: a reader cannot
/// recover lexical forms already normalized by its storage backend.
/// During a consistent read, identical patterns must yield the same first quad;
/// no lexical sorting is required. Borrowed views use this stable representative
/// to deduplicate graph contexts without retaining all previously visited triples.
pub trait GraphRead {
    /// Explicit focus discovery authority, independent of value-cache admission.
    /// Handled-empty source batches never select the lexical route.
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource>;
    /// Explicit selected-value authority; None is the deliberate lexical route.
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource>;

    /// Selected SP-unbound-object state. Legacy lexical owners explicitly return None.
    fn boolean_object_state(
        &self,
        row: &GeneralizedQuad,
    ) -> Result<Option<crate::BuiltinBooleanState>>;

    /// Stream matching quads. Read failures must remain errors, never omissions.
    /// Retain the source borrow, not the caller's temporary pattern references.
    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, Self>;

    /// Stream query rows, borrowing dictionary words where the source permits it.
    /// The physical pattern, stable-first and error contracts equal `matching_quads`.
    /// Rows borrow the source, never the caller's temporary pattern references.
    fn matching_query_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<InternalQuad<TermCow<'a>>>> + use<'a, Self> {
        self.matching_quads(subject, predicate, object, graph)
            .map(|quad| quad.map(crate::query_graph::owned_quad))
    }

    /// Stream each named graph exactly once, including empty backend graphs.
    /// Iteration must not materialize the set of graph names.
    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_;

    /// Test graph existence, including empty graphs in capable storage backends.
    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool>;

    /// Whether any named graph exists (empty graphs included where stored).
    fn has_named_graphs(&self) -> Result<bool> {
        Ok(self.named_graphs().next().transpose()?.is_some())
    }
}

impl GraphRead for Dataset {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        None
    }
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        None
    }

    fn boolean_object_state(
        &self,
        _row: &oxigraph::model::GeneralizedQuad,
    ) -> crate::Result<Option<crate::BuiltinBooleanState>> {
        Ok(None)
    }

    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a> {
        // This legacy syntax dataset cannot store generalized positions. An
        // unrepresentable bound term therefore has no matching row here;
        // native snapshots/transactions below keep the full term domain.
        let subject: Option<NamedOrBlankNodeRef<'_>> = match subject {
            Some(TermRef::NamedNode(node)) => Some(node.into()),
            Some(TermRef::BlankNode(node)) => Some(node.into()),
            Some(_) => return Box::new(std::iter::empty()) as Box<dyn Iterator<Item = _>>,
            None => None,
        };
        let predicate = match predicate {
            Some(TermRef::NamedNode(node)) => Some(node),
            Some(_) => return Box::new(std::iter::empty()),
            None => None,
        };
        Box::new(
            self.quads_for_pattern(subject, predicate, object, graph)
                .map(|quad| Ok(GeneralizedQuad::from(quad.into_owned()))),
        )
    }

    fn matching_query_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<InternalQuad<TermCow<'a>>>> + use<'a> {
        let subject: Option<NamedOrBlankNodeRef<'_>> = match subject {
            Some(TermRef::NamedNode(node)) => Some(node.into()),
            Some(TermRef::BlankNode(node)) => Some(node.into()),
            Some(_) => return Box::new(std::iter::empty()) as Box<dyn Iterator<Item = _>>,
            None => None,
        };
        let predicate = match predicate {
            Some(TermRef::NamedNode(node)) => Some(node),
            Some(_) => return Box::new(std::iter::empty()),
            None => None,
        };
        Box::new(
            self.quads_for_pattern(subject, predicate, object, graph)
                .map(|quad| Ok(crate::query_graph::borrowed_quad(quad.into()))),
        )
    }

    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        // Select one indexed representative per graph; retain no graph-name set.
        self.iter().filter_map(|quad| {
            let name = match quad.graph_name {
                GraphNameRef::NamedNode(node) => NamedOrBlankNode::from(node.into_owned()),
                GraphNameRef::BlankNode(node) => NamedOrBlankNode::from(node.into_owned()),
                GraphNameRef::DefaultGraph => return None,
            };
            (self.quads_for_graph_name(quad.graph_name).next() == Some(quad)).then_some(Ok(name))
        })
    }
    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        Ok(self.quads_for_graph_name(graph.as_ref()).next().is_some())
    }

    fn has_named_graphs(&self) -> Result<bool> {
        Ok(self.has_named_graph_quads())
    }
}

impl<'tx> GraphRead for Transaction<'tx> {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        None
    }
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        None
    }

    fn boolean_object_state(
        &self,
        _row: &oxigraph::model::GeneralizedQuad,
    ) -> crate::Result<Option<crate::BuiltinBooleanState>> {
        Ok(None)
    }

    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, 'tx> {
        self.generalized_quads_for_pattern(subject, predicate, object, graph)
            .map(|quad| {
                quad.map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
            })
    }

    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        Transaction::named_graphs(self).map(|graph| {
            graph.map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
        })
    }

    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        Transaction::contains_named_graph(self, graph.as_ref())
            .map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
    }
}

impl GraphRead for ReadSnapshot {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        None
    }
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        None
    }

    fn boolean_object_state(
        &self,
        _row: &oxigraph::model::GeneralizedQuad,
    ) -> crate::Result<Option<crate::BuiltinBooleanState>> {
        Ok(None)
    }

    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a> {
        self.generalized_quads_for_pattern(subject, predicate, object, graph)
            .map(|quad| {
                quad.map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
            })
    }

    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        ReadSnapshot::named_graphs(self).map(|graph| {
            graph.map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
        })
    }

    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        ReadSnapshot::contains_named_graph(self, graph.as_ref())
            .map_err(|error| Error::Runtime(format!("Storage read failed: {error}")))
    }
}

#[cfg(test)]
#[path = "graph_read_generalized_tests.rs"]
mod generalized_tests;

#[path = "graph_read_generalized.rs"]
mod generalized;
