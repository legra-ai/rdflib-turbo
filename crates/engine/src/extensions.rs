//! Callbacks into a host for SHACL extensions that the host, not this engine, implements.
//!
//! The host is optional. Without one, validation never leaves native code and no
//! extension point is consulted: every check below is guarded by data computed at
//! compile time or by the presence of the host, never by per-node work.
//!
//! With a host, the evaluator calls it at the points the reference validator
//! (pySHACL) would call a registered extension: a function expression or SPARQL
//! call of a host function, an `sh:target` declaration the host resolves, the
//! extra constraints of a shape after its native constraints, and a rule the host
//! applies. A host error stops validation and is returned unchanged.
use oxigraph::model::*;

use crate::{GraphRead, Result};

/// The data graph a callback reads, streamed from the engine's current state.
pub trait ExtensionGraph {
    /// Visit every quad of the data as the evaluator currently sees it.
    fn visit_quads(&self, visit: &mut dyn FnMut(Quad) -> Result<()>) -> Result<()>;
}

/// Adapts any engine graph view to the object-safe callback graph.
pub(crate) struct ExtensionGraphView<'a, G: GraphRead + ?Sized>(pub(crate) &'a G);

impl<G: GraphRead + ?Sized> ExtensionGraph for ExtensionGraphView<'_, G> {
    fn visit_quads(&self, visit: &mut dyn FnMut(Quad) -> Result<()>) -> Result<()> {
        for quad in self
            .0
            .matching_quads(None, None, None, Some(GraphNameRef::DefaultGraph))
        {
            let quad = quad?;
            let subject = match quad.subject {
                Term::NamedNode(node) => NamedOrBlankNode::from(node),
                Term::BlankNode(node) => NamedOrBlankNode::from(node),
                // Generalized statements have no RDF 1.1 transport to the host.
                _ => continue,
            };
            let Term::NamedNode(predicate) = quad.predicate else {
                continue;
            };
            visit(Quad::new(
                subject,
                predicate,
                quad.object,
                GraphName::DefaultGraph,
            ))?;
        }
        Ok(())
    }
}

/// One validation result produced by a host constraint, in report form.
pub struct ExtensionResult {
    /// The focus node of the result.
    pub focus: Term,
    /// `sh:sourceConstraintComponent`.
    pub component: NamedNode,
    /// `sh:value`, when the host reports one.
    pub value: Option<Term>,
    /// `sh:resultPath`, when the host reports one.
    pub path: Option<Term>,
    /// `sh:sourceConstraint`, when the host reports one.
    pub source_constraint: Option<Term>,
    /// Every `sh:resultMessage` of the result.
    pub messages: Vec<Term>,
    /// The host's own text description of the result.
    pub text: String,
}

/// What callbacks have changed in the data that they got.
#[derive(Default)]
pub struct HostChanges {
    /// New statements for the default graph.
    pub added: Vec<Triple>,
    /// Statements that an earlier `added` had. Others stay as they are.
    pub removed: Vec<Triple>,
}

/// A host implementing SHACL extensions registered outside this engine.
pub trait ExtensionHost: Send + Sync {
    /// The optional flag of each parameter of a host function, or `None` when
    /// `name` is not a host function.
    fn function(&self, name: &NamedNode) -> Result<Option<Vec<bool>>>;

    /// Call a host function. `None` arguments are absent optional arguments.
    fn call_function(
        &self,
        data: &dyn ExtensionGraph,
        name: &NamedNode,
        arguments: &[Option<Term>],
    ) -> Result<Option<Term>>;

    /// The focus nodes of an `sh:target` declaration of `shape`, or `None`
    /// when the host leaves the declaration to the engine.
    fn targets(
        &self,
        data: &dyn ExtensionGraph,
        shape: &Term,
        declaration: &Term,
    ) -> Result<Option<Vec<Term>>>;

    /// Whether `shape` has constraints the host evaluates.
    fn constrains(&self, shape: &Term) -> Result<bool>;

    /// Whether the host evaluates `component` on `shape`, for which the component has a
    /// validator in JavaScript only. Without JavaScript the constraint is ignored, which the
    /// host reports to the user. `None` means that the host runs JavaScript, but not this.
    fn runs_validator(&self, shape: &Term, component: &NamedNode) -> Result<Option<bool>>;

    /// Evaluate the host constraints of `shape` for each focus node and its value nodes.
    fn validate(
        &self,
        data: &dyn ExtensionGraph,
        shape: &Term,
        focus_values: &[(Term, Vec<Term>)],
    ) -> Result<Vec<ExtensionResult>>;

    /// The triples a host rule of `shape` constructs for one focus node, or
    /// `None` when the host does not implement the rule.
    fn rule(
        &self,
        data: &dyn ExtensionGraph,
        shape: &Term,
        rule: &Term,
        focus: &Term,
    ) -> Result<Option<Vec<GeneralizedTriple>>>;

    /// What callbacks have changed in their data since the last call of this.
    ///
    /// The engine asks after each rule, so that what runs later sees it.
    fn take_changes(&self) -> Result<HostChanges> {
        Ok(HostChanges::default())
    }

    /// The engine changed the data after an earlier callback read it.
    fn data_changed(&self) {}

    /// A rule gave facts about a literal, which `visit_quads` never visits.
    fn facts_about_literals(&self) {}
}

/// A shared host handle carried by validation options.
#[derive(Clone)]
pub struct Extensions(pub std::sync::Arc<dyn ExtensionHost>);

impl std::fmt::Debug for Extensions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Extensions")
    }
}

impl std::ops::Deref for Extensions {
    type Target = dyn ExtensionHost;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}
