//! Rule-only execution on the existing transaction owner, with deferred acceptance.

use oxigraph::model::{Dataset, GraphName};
use oxigraph::store::Transaction;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyshacl_turbo_engine::{CompiledShapes, LeftOutFacts, Options};
use std::sync::Arc;

use super::NativeTransaction;
use super::operations::{Operation, Reply};
use super::session::Session;
use super::shacl_inference::Preparation;
use crate::Result;
use crate::shacl::InferenceStage;

/// pySHACL `shacl_rules`: inoculate, pre-infer, then expand, all staged privately.
pub(super) fn expand(
    transaction: &Transaction<'_>,
    shapes: &CompiledShapes,
    options: Options,
    graph: Option<GraphName>,
    preparation: Preparation<'_>,
) -> Result<Reply> {
    super::shacl_inference::expand(transaction, shapes, options, graph, preparation)
        .map(|output| Reply::StagedRules(Box::new(output)))
}

impl NativeTransaction {
    pub(crate) fn prepare_rules(
        &self,
        shapes: Arc<CompiledShapes>,
        options: Options,
        graph: Option<GraphName>,
        ontology: Option<Arc<Dataset>>,
        inference: Option<InferenceStage>,
    ) -> Result<PreparedRules> {
        let operation = |options| Operation::ExpandRules {
            shapes,
            options,
            graph,
            ontology,
            inference: inference.map(Box::new),
        };
        match self.session.execute_shapes(options, operation)? {
            Reply::PreparedRules(output) => {
                let (output, revision) = *output;
                Ok(PreparedRules {
                    session: self.session.clone(),
                    warnings: Some(output.warnings),
                    left_out: output.left_out,
                    diagnostics: output.diagnostics,
                    revision: Some(revision),
                })
            }
            _ => unreachable!("native prepared rule output type"),
        }
    }
}

/// Retain the caller's staged rule output until Python accepts its warnings.
#[pyclass(module = "rdflib_turbo._native")]
pub(crate) struct PreparedRules {
    session: Arc<Session>,
    warnings: Option<Vec<String>>,
    left_out: Vec<LeftOutFacts>,
    diagnostics: bool,
    revision: Option<u64>,
}

#[pymethods]
impl PreparedRules {
    /// Whether pre-inference reported errors, so the caller binds owlrl's `err` prefix.
    fn has_diagnostics(&self) -> bool {
        self.diagnostics
    }

    fn output(&mut self, py: Python<'_>) -> PyResult<Vec<String>> {
        shacl_bindings::log_left_out_facts(py, &std::mem::take(&mut self.left_out));
        self.warnings
            .take()
            .ok_or_else(|| PyRuntimeError::new_err("Rule output was already consumed"))
    }

    fn accept(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.warnings.is_some() {
            return Err(PyRuntimeError::new_err(
                "Rule output must be consumed before acceptance",
            ));
        }
        let revision = self
            .revision
            .take()
            .ok_or_else(|| PyRuntimeError::new_err("Rule output was already accepted"))?;
        py.detach(|| self.session.accept_validation(revision))
            .map_err(crate::error)
    }
}

impl Drop for PreparedRules {
    fn drop(&mut self) {
        if self.revision.is_some() {
            let _ = self.session.finish(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use oxigraph::model::*;
    use oxigraph::store::Store;
    use pyshacl_turbo_engine::{CompiledShapes, IndexedShapesSource, Options};
    use turbo_rdf_io::RdfSyntax;

    use crate::store::operations::{Operation, Reply};
    use crate::store::session::{Control, Session};

    fn node(value: &str) -> NamedNode {
        NamedNode::new(format!("urn:{value}")).unwrap()
    }

    fn shapes() -> Arc<CompiledShapes> {
        let source = IndexedShapesSource::parse_graph(
            "@prefix sh:<http://www.w3.org/ns/shacl#>. <urn:S> a sh:NodeShape; sh:targetSubjectsOf <urn:p>; sh:class <urn:Missing>; sh:rule [a sh:TripleRule; sh:subject sh:this; sh:predicate <urn:q>; sh:object [sh:path <urn:p>]].",
            RdfSyntax::Turtle,
            None,
        ).unwrap();
        Arc::new(CompiledShapes::compile(source, true).unwrap())
    }

    #[test]
    fn scoped_rules_stage_only_derived_facts_without_running_constraints() {
        for graph in [
            GraphName::DefaultGraph,
            node("selected").into(),
            BlankNode::new("selected").unwrap().into(),
        ] {
            let store = Store::new().unwrap();
            let mut transaction = store.start_transaction().unwrap();
            let value = Literal::new_typed_literal("01", node("datatype"));
            transaction.insert(&Quad::new(
                node("s"),
                node("p"),
                value.clone(),
                graph.clone(),
            ));
            transaction.insert(&Quad::new(
                node("other"),
                node("p"),
                node("outside"),
                node("hidden"),
            ));
            let Reply::StagedRules(output) = (Operation::ExpandRules {
                shapes: shapes(),
                options: Options::default(),
                graph: Some(graph.clone()),
                ontology: None,
                inference: None,
            })
            .execute(&mut transaction)
            .unwrap() else {
                panic!("rule-only operation returned a validation report");
            };
            let (output, additions) = *output;
            assert!(output.warnings.is_empty());
            assert!(!output.diagnostics);
            let derived = Quad::new(node("s"), node("q"), value, graph);
            assert!(!transaction.contains(&derived).unwrap());
            assert_eq!(additions.data.len(), 1);
            additions.apply(&mut transaction);
            assert!(transaction.contains(&derived).unwrap());
            assert_eq!(transaction.len().unwrap(), 3);
        }
    }

    #[test]
    fn owner_keeps_rule_output_private_until_revision_checked_acceptance() {
        let store = Store::new().unwrap();
        store
            .insert(&Quad::new(
                node("s"),
                node("p"),
                node("value"),
                GraphName::DefaultGraph,
            ))
            .unwrap();
        let owner = Session::start(Arc::new(Mutex::new(Control::new(store.clone())))).unwrap();
        let Reply::PreparedRules(output) = owner
            .execute(Operation::ExpandRules {
                shapes: shapes(),
                options: Options::default(),
                graph: None,
                ontology: None,
                inference: None,
            })
            .unwrap()
        else {
            panic!("missing prepared rule output");
        };
        let (output, revision) = *output;
        assert!(output.warnings.is_empty());
        let derived = Quad::new(node("s"), node("q"), node("value"), GraphName::DefaultGraph);
        assert!(!store.contains(&derived).unwrap());
        owner.accept_validation(revision).unwrap();
        assert!(!store.contains(&derived).unwrap());
        owner.finish(true).unwrap();
        assert!(store.contains(&derived).unwrap());
    }
}
