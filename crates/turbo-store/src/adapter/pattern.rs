//! Exact quad patterns with an explicit graph scope.
use oxigraph::model::{GraphNameRef, TermRef};

/// Which graphs a scan reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphScope<'a> {
    /// Every graph, the default graph included, without forming a union.
    AllGraphs,
    /// Exactly one graph; `GraphNameRef::DefaultGraph` is the default graph.
    Graph(GraphNameRef<'a>),
}

impl<'a> GraphScope<'a> {
    /// The storage graph filter: `None` matches every graph.
    #[must_use]
    pub const fn graph_filter(self) -> Option<GraphNameRef<'a>> {
        match self {
            Self::AllGraphs => None,
            Self::Graph(graph) => Some(graph),
        }
    }
}

/// A quad pattern over exact stored terms; `None` positions are unbound.
///
/// Bound terms match by exact storage identity: lexical form, datatype and
/// language spelling, never datatype value. Every position accepts any term,
/// because the store keeps generalized statements (ADR 0065).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuadPattern<'a> {
    subject: Option<TermRef<'a>>,
    predicate: Option<TermRef<'a>>,
    object: Option<TermRef<'a>>,
    scope: GraphScope<'a>,
}

impl<'a> QuadPattern<'a> {
    /// The pattern matching every quad in every graph.
    #[must_use]
    pub const fn everything() -> Self {
        Self {
            subject: None,
            predicate: None,
            object: None,
            scope: GraphScope::AllGraphs,
        }
    }

    /// Bind the subject.
    #[must_use]
    pub const fn subject(mut self, subject: TermRef<'a>) -> Self {
        self.subject = Some(subject);
        self
    }

    /// Bind the predicate.
    #[must_use]
    pub const fn predicate(mut self, predicate: TermRef<'a>) -> Self {
        self.predicate = Some(predicate);
        self
    }

    /// Bind the object.
    #[must_use]
    pub const fn object(mut self, object: TermRef<'a>) -> Self {
        self.object = Some(object);
        self
    }

    /// Restrict the scan to `scope`.
    #[must_use]
    pub const fn in_scope(mut self, scope: GraphScope<'a>) -> Self {
        self.scope = scope;
        self
    }

    /// The bound positions and graph filter in storage argument order.
    #[must_use]
    pub const fn parts(
        self,
    ) -> (
        Option<TermRef<'a>>,
        Option<TermRef<'a>>,
        Option<TermRef<'a>>,
        Option<GraphNameRef<'a>>,
    ) {
        (
            self.subject,
            self.predicate,
            self.object,
            self.scope.graph_filter(),
        )
    }
}
