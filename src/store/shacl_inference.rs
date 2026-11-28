//! Borrow inoculation, inference and validation from the same stable native view.
use oxigraph::model::{Dataset, GraphName, NamedNode};
use pyshacl_turbo_engine::{CompiledShapes, GraphRead, Options, ScopedGraph};

use super::shacl::ValidationDelta;
use crate::Result;
use crate::inference::{BorrowedInference, InferenceDelta};
use crate::shacl::{InferenceStage, InoculationScope, Report};

/// The private stages that precede one validation, in pySHACL's order.
pub(super) struct Preparation<'a> {
    pub ontology: Option<&'a Dataset>,
    pub inference: Option<InferenceStage>,
}

/// Staged output: the report, rule additions and both private overlays.
type Staged = (Report, Dataset, InferenceDelta, InferenceDelta);

pub(super) fn validate<G: GraphRead + ?Sized>(
    source: &G,
    shapes: &CompiledShapes,
    options: Options,
    inplace: bool,
    graph: Option<GraphName>,
    preparation: Preparation<'_>,
) -> Result<(Report, ValidationDelta)> {
    let (report, rules, inoculated, inferred) = if let Some(graph) = &graph {
        let scoped = ScopedGraph::new(source, graph.clone());
        preparation.stage(&scoped, shapes, options, true, GraphName::DefaultGraph)?
    } else {
        preparation.stage(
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
        report,
        ValidationDelta {
            data: if inplace { rules } else { Dataset::new() },
            inoculation: kept(inoculated),
            inference: kept(inferred),
            graph,
        },
    ))
}

impl Preparation<'_> {
    fn stage<G: GraphRead + ?Sized>(
        self,
        source: &G,
        shapes: &CompiledShapes,
        options: Options,
        scoped: bool,
        inferred: GraphName,
    ) -> Result<Staged> {
        let Some(ontology) = self.ontology else {
            let (report, rules, delta) = infer(source, shapes, options, inferred, self.inference)?;
            return Ok((report, rules, InferenceDelta::default(), delta));
        };
        let inoculated =
            InoculationScope::stage(source, ontology, InoculationScope::destination(scoped))?;
        let (report, rules, delta) = infer(&inoculated, shapes, options, inferred, self.inference)?;
        Ok((report, rules, inoculated.into_delta(), delta))
    }
}

fn infer<G: GraphRead + ?Sized>(
    source: &G,
    shapes: &CompiledShapes,
    mut options: Options,
    destination: GraphName,
    inference: Option<InferenceStage>,
) -> Result<(Report, Dataset, InferenceDelta)> {
    let Some(inference) = inference else {
        let output = shapes.validate_delta(source, options)?;
        return Ok((
            Report::try_new(output.report)?,
            output.additions,
            InferenceDelta::default(),
        ));
    };
    let mut source = BorrowedInference::new(source, destination);
    let outcome = source.expand(inference.mode.name(), inference.request)?;
    outcome.bind_namespace(&mut options.namespaces);
    let output = shapes.validate_delta(&source, options)?;
    let report =
        Report::try_new(output.report)?.with_diagnostics(!outcome.error_messages.is_empty());
    Ok((report, output.additions, source.into_delta()))
}

#[cfg(test)]
#[path = "shacl_inference_tests.rs"]
mod tests;
