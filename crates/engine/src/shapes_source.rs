//! Owned indexed shapes over one pinned native relation, without a base copy.

use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::*;
use oxigraph::store::{ReadSnapshot, Store};
use std::sync::Arc;

use crate::{Error, GraphRead, LogicalOrder, LogicalOrderBuilder, Result, ScopedGraph, UnionGraph};

/// A compiled shapes source retaining its actual immutable storage version.
///
/// A selected physical context is exposed as the sole logical default graph.
/// An absent scope exposes the dataset union as default and retains its named
/// contexts, including empty graphs. Neither form copies or reindexes rows.
#[derive(Clone)]
pub struct IndexedShapesSource {
    snapshot: Arc<ReadSnapshot>,
    scope: Option<GraphName>,
    order: Arc<LogicalOrder>,
}

impl IndexedShapesSource {
    /// Own an existing committed read version and its exact logical scope.
    pub fn new(snapshot: ReadSnapshot, scope: Option<GraphName>) -> Self {
        Self {
            snapshot: Arc::new(snapshot),
            scope,
            order: Arc::default(),
        }
    }

    /// Attach the source order of repeated logical parameters.
    ///
    /// Without it, their values follow the storage's own iteration order.
    pub fn with_logical_order(mut self, order: LogicalOrder) -> Self {
        self.order = Arc::new(order);
        self
    }

    /// One logical parameter's values, in source order where it is known.
    pub(crate) fn logical_values(&self, shape: &Term, parameter: &str) -> Result<Vec<Term>> {
        match self.order.get(shape, parameter) {
            Some(terms) => Ok(terms.to_vec()),
            None => crate::graph::values(self, shape, parameter),
        }
    }

    /// Parse one syntax graph directly into its owned indexed source.
    pub fn parse_graph(text: &str, format: RdfFormat, base_iri: Option<&str>) -> Result<Self> {
        Self::parse_with(
            text,
            RdfParser::from_format(format).without_named_graphs(),
            base_iri,
            Some(GraphName::DefaultGraph),
        )
    }

    /// Stream a syntax parser directly into the retained indexed relation.
    ///
    /// Parsing never builds an intermediate syntax dataset or quad collection.
    /// The syntax parser keeps its own strict term-domain validation; broader
    /// programmatic term acceptance belongs to the typed shapes-input boundary.
    pub fn parse(
        text: &str,
        format: RdfFormat,
        base_iri: Option<&str>,
        scope: Option<GraphName>,
    ) -> Result<Self> {
        Self::parse_with(text, RdfParser::from_format(format), base_iri, scope)
    }

    fn parse_with(
        text: &str,
        mut parser: RdfParser,
        base_iri: Option<&str>,
        scope: Option<GraphName>,
    ) -> Result<Self> {
        if let Some(base) = base_iri {
            parser = parser
                .with_base_iri(base)
                .map_err(|error| Error::Invalid(format!("Invalid base IRI: {error}")))?;
        }
        let store = Store::new().map_err(|error| Error::Runtime(error.to_string()))?;
        let mut transaction = store
            .start_transaction()
            .map_err(|error| Error::Runtime(error.to_string()))?;
        let mut order = LogicalOrderBuilder::default();
        for quad in parser.for_slice(text.as_bytes()) {
            let quad = quad.map_err(|error| Error::Invalid(format!("RDF parse error: {error}")))?;
            transaction.insert(&quad);
            if scope.as_ref().is_none_or(|scope| *scope == quad.graph_name) {
                order.observe(
                    quad.subject.as_ref().into(),
                    quad.predicate.as_ref().into(),
                    quad.object.as_ref(),
                );
            }
        }
        transaction
            .commit()
            .map_err(|error| Error::Runtime(error.to_string()))?;
        Ok(Self::new(store.read_snapshot(), scope).with_logical_order(order.finish()))
    }
}

impl GraphRead for IndexedShapesSource {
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
        match &self.scope {
            Some(scope) => ScopedGraph::matching_source(
                self.snapshot.as_ref(),
                scope.as_ref(),
                subject,
                predicate,
                object,
                graph,
            ),
            None => UnionGraph::matching_source(
                self.snapshot.as_ref(),
                crate::graph_views::SingleGraph::MaybeNamed,
                subject,
                predicate,
                object,
                graph,
            ),
        }
    }

    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        let names: Box<dyn Iterator<Item = Result<NamedOrBlankNode>> + '_> = match &self.scope {
            Some(_) => Box::new(std::iter::empty()),
            None => Box::new(GraphRead::named_graphs(self.snapshot.as_ref())),
        };
        names
    }

    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        match &self.scope {
            Some(_) => Ok(false),
            None => GraphRead::contains_named_graph(self.snapshot.as_ref(), graph),
        }
    }
}
