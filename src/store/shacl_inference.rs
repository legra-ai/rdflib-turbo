//! Borrow inoculation, inference and validation from the same stable native view.
use oxigraph::model::{Dataset, GraphName, NamedNode};
use pyshacl_turbo_engine::{CompiledShapes, GraphRead, LeftOutFacts, Options, ScopedGraph};

use super::shacl::ValidationDelta;
use crate::Result;
use crate::inference::{BorrowedInference, InferenceDelta};
use crate::shacl::{InferenceStage, InoculationScope, Report};

/// The private stages that precede one validation, in pySHACL's order.
pub(super) struct Preparation<'a> {
    pub ontology: Option<&'a Dataset>,
    pub inference: Option<InferenceStage>,
}

/// Staged output: the phase output, its additions and both private overlays.
type Staged<T> = (T, Dataset, InferenceDelta, InferenceDelta);

/// Rule expansion output: recursion warnings, and whether inference reported errors.
pub(super) struct RuleOutput {
    pub warnings: Vec<String>,
    pub diagnostics: bool,
    /// What rules say about literals, which the store cannot have.
    pub left_out: Vec<LeftOutFacts>,
}

/// The shapes work that runs over the staged view, after inoculation and inference.
pub(super) trait Phase {
    type Output;

    /// Run over `source`; `diagnostics` is true when pre-inference reported errors.
    fn run<G: GraphRead + ?Sized>(
        &self,
        shapes: &CompiledShapes,
        source: &G,
        options: Options,
        diagnostics: bool,
    ) -> Result<(Self::Output, Dataset)>;
}

/// pySHACL `Validator.run`: a report, plus rule additions in advanced mode.
pub(super) struct Validation;

impl Phase for Validation {
    type Output = Report;

    fn run<G: GraphRead + ?Sized>(
        &self,
        shapes: &CompiledShapes,
        source: &G,
        options: Options,
        diagnostics: bool,
    ) -> Result<(Report, Dataset)> {
        let output = shapes.validate_delta(source, options)?;
        Ok((
            Report::beside_graph(output.report)?.with_diagnostics(diagnostics),
            output.additions,
        ))
    }
}

/// pySHACL `RuleExpandRunner.run`: rule additions without a report.
pub(super) struct RuleExpansion;

impl Phase for RuleExpansion {
    type Output = RuleOutput;

    fn run<G: GraphRead + ?Sized>(
        &self,
        shapes: &CompiledShapes,
        source: &G,
        options: Options,
        diagnostics: bool,
    ) -> Result<(RuleOutput, Dataset)> {
        let output = shapes.expand_staged(source, options)?;
        Ok((
            RuleOutput {
                warnings: output.recursion_warnings,
                diagnostics,
                left_out: output.left_out,
            },
            output.graph,
        ))
    }
}

pub(super) fn validate<G: GraphRead + ?Sized>(
    source: &G,
    shapes: &CompiledShapes,
    options: Options,
    inplace: bool,
    graph: Option<GraphName>,
    preparation: Preparation<'_>,
) -> Result<(Report, ValidationDelta)> {
    let (report, delta) = preparation.run(&Validation, source, shapes, options, inplace, graph)?;
    let report = if inplace {
        report
    } else {
        report.without_graph()
    };
    Ok((report, delta))
}

/// Expand rules over the inoculated and inferred view; all three deltas are kept.
pub(super) fn expand<G: GraphRead + ?Sized>(
    source: &G,
    shapes: &CompiledShapes,
    options: Options,
    graph: Option<GraphName>,
    preparation: Preparation<'_>,
) -> Result<(RuleOutput, ValidationDelta)> {
    preparation.run(&RuleExpansion, source, shapes, options, true, graph)
}

impl Preparation<'_> {
    fn run<G: GraphRead + ?Sized, P: Phase>(
        self,
        phase: &P,
        source: &G,
        shapes: &CompiledShapes,
        options: Options,
        inplace: bool,
        graph: Option<GraphName>,
    ) -> Result<(P::Output, ValidationDelta)> {
        let (output, rules, inoculated, inferred) = if let Some(graph) = &graph {
            let scoped = ScopedGraph::new(source, graph.clone());
            self.stage(
                phase,
                &scoped,
                shapes,
                options,
                true,
                GraphName::DefaultGraph,
            )?
        } else {
            self.stage(
                phase,
                source,
                shapes,
                options,
                false,
                NamedNode::new_unchecked("urn:pyshacl:inference").into(),
            )?
        };
        let kept = |delta: InferenceDelta| {
            if inplace {
                delta
            } else {
                InferenceDelta::default()
            }
        };
        Ok((
            output,
            ValidationDelta {
                data: if inplace { rules } else { Dataset::new() },
                inoculation: kept(inoculated),
                inference: kept(inferred),
                graph,
            },
        ))
    }

    fn stage<G: GraphRead + ?Sized, P: Phase>(
        self,
        phase: &P,
        source: &G,
        shapes: &CompiledShapes,
        options: Options,
        scoped: bool,
        inferred: GraphName,
    ) -> Result<Staged<P::Output>> {
        let Some(ontology) = self.ontology else {
            let (output, rules, delta) =
                infer(phase, source, shapes, options, inferred, self.inference)?;
            return Ok((output, rules, InferenceDelta::default(), delta));
        };
        let inoculated =
            InoculationScope::stage(source, ontology, InoculationScope::destination(scoped))?;
        let (output, rules, delta) = infer(
            phase,
            &inoculated,
            shapes,
            options,
            inferred,
            self.inference,
        )?;
        Ok((output, rules, inoculated.into_delta(), delta))
    }
}

fn infer<G: GraphRead + ?Sized, P: Phase>(
    phase: &P,
    source: &G,
    shapes: &CompiledShapes,
    mut options: Options,
    destination: GraphName,
    inference: Option<InferenceStage>,
) -> Result<(P::Output, Dataset, InferenceDelta)> {
    let Some(inference) = inference else {
        let (output, additions) = phase.run(shapes, source, options, false)?;
        return Ok((output, additions, InferenceDelta::default()));
    };
    // Preparation uses the default destination only for an exact scoped source.
    // Inoculation retains that scope; dataset unions keep their separate context.
    let mut source = if destination.is_default_graph() {
        BorrowedInference::new_scoped(source)?
    } else {
        BorrowedInference::new(source, destination)
    };
    let outcome = source.expand(inference.mode.name(), inference.request)?;
    source.separate_graphs();
    outcome.bind_namespace(&mut options.namespaces);
    let (output, additions) =
        phase.run(shapes, &source, options, !outcome.error_messages.is_empty())?;
    Ok((output, additions, source.into_delta()))
}

#[cfg(test)]
#[path = "shacl_inference_tests.rs"]
mod tests;
