//! Opt-in native adapter verification. Not enabled by published Python wheels.
use crate::{
    Error, GraphRead, Result,
    functions::{Functions, NativeQuery},
    graph::*,
};
use inference_engine::shacl12::{Controller, Limits, Plan, Rule, RuleBackend, Work};
use oxigraph::{
    model::*,
    sparql::QueryResults,
    store::{ReadSnapshot, Store},
};
use rdf_structural_model::Literal as ModelLiteral;
use shacl_structural_model::inference::{ConstructQuery, RuleNumber, RuleSchedule};
use spargebra::{Query, SparqlParser};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

/// Preflight-checked global SPARQL rules for native adapter verification.
///
/// This deliberately limited, opt-in API is not full SHACL 1.2 support. Shape
/// rules, templates, derived/temporary triples and rule sets are rejected.
/// Existing AF compilation and execution do not use this type.
pub struct InferenceRules {
    plan: Plan<usize>,
    queries: Vec<NativeQuery>,
}

impl InferenceRules {
    /// Compile a bounded programme using shared checked schedule/query declarations.
    /// Every query is parsed before any data can be evaluated.
    pub fn compile(
        graph: &(impl GraphRead + ?Sized),
        namespaces: &[(String, String)],
        maximum_rules: usize,
    ) -> Result<Self> {
        for property in [
            "rule",
            "condition",
            "expectedPredicate",
            "ruleProcessor",
            "hasRule",
            "includesRuleSet",
        ] {
            if graph
                .matching_quads(None, Some(iri(SH, property).as_ref().into()), None, None)
                .next()
                .transpose()?
                .is_some()
            {
                return Err(Error::Unsupported(format!("SHACL 1.2 sh:{property}")));
            }
        }
        let mut nodes = Vec::new();
        // A finite rule catalogue is explicitly bounded before retaining identities.
        for quad in graph.matching_quads(None, Some(iri(RDF, "type").as_ref().into()), None, None) {
            let quad = quad?;
            if [
                "Rule",
                "TripleRule",
                "SPARQLRuleTemplate",
                "SPARQLFunction",
                "JSFunction",
                "Function",
            ]
            .iter()
            .any(|kind| quad.object == Term::from(iri(SH, kind)))
            {
                return Err(Error::Unsupported(format!(
                    "SHACL 1.2 rule type {}",
                    quad.object
                )));
            }
            if quad.object != Term::from(iri(SH, "SPARQLRule")) || nodes.contains(&quad.subject) {
                continue;
            }
            if nodes.len() == maximum_rules {
                return Err(Error::Invalid("SHACL rule-count limit exceeded".into()));
            }
            nodes.push(quad.subject);
        }
        // A construct on an unsupported rule type must not disappear as a no-op.
        for quad in
            graph.matching_quads(None, Some(iri(SH, "construct").as_ref().into()), None, None)
        {
            let quad = quad?;
            if !nodes.contains(&quad.subject) {
                return Err(Error::Unsupported(format!(
                    "SHACL 1.2 rule type on {}",
                    quad.subject
                )));
            }
        }
        let mut rules = Vec::new();
        let mut queries = Vec::new();
        for node in nodes {
            if checked_boolean(graph, &node, "deactivated")?.unwrap_or(false) {
                continue;
            }
            let mut schedule = RuleSchedule::new();
            if let Some(number) = number(graph, &node, "layer")? {
                schedule = schedule.with_layer(number);
            }
            if let Some(number) = number(graph, &node, "order")? {
                schedule = schedule.with_order(number);
            }
            if let Some(run_once) = checked_boolean(graph, &node, "runOnce")? {
                schedule = schedule.with_run_once(run_once);
            }
            let Some(Term::Literal(text)) = one(graph, &node, "construct")? else {
                return Err(Error::Invalid(format!(
                    "Missing string sh:construct on {node}"
                )));
            };
            let body = ConstructQuery::try_new(model_literal(&text)?).map_err(invalid)?;
            let prefixes =
                crate::sparql::prefixes(graph, values(graph, &node, "prefixes")?, namespaces)?;
            let parsed = SparqlParser::new()
                .parse_query(&format!("{prefixes}\n{}", body.text()))
                .map_err(invalid)?;
            if !matches!(&parsed, Query::Construct { dataset: None, .. }) {
                return Err(Error::Invalid(
                    "SHACL rule requires CONSTRUCT without FROM".into(),
                ));
            }
            rules.push(Rule::new(queries.len(), schedule));
            queries.push(NativeQuery::new(parsed));
        }
        let plan = Plan::try_new(rules, maximum_rules).map_err(invalid)?;
        Ok(Self { plan, queries })
    }

    /// Return only inferred triples after complete success. The selected base
    /// must remain pinned for this borrow; named graphs retain their contexts.
    /// Work/output/iteration exhaustion or cancellation discards the entire attempt.
    /// Staging is indexed and bounded by the finite charged-work budget.
    pub async fn infer<G: GraphRead + Sync + ?Sized>(
        &self,
        base: &G,
        limits: Limits,
        cancelled: &AtomicBool,
    ) -> Result<Store> {
        let mut backend = Backend {
            base,
            queries: &self.queries,
            cancelled,
            inferred: Store::new().map_err(runtime)?,
            pending: Store::new().map_err(runtime)?,
        };
        Controller::new(limits)
            .run(&self.plan, &mut backend)
            .await
            .map_err(runtime)?;
        Ok(backend.inferred)
    }
}

fn invalid(error: impl std::fmt::Display) -> Error {
    Error::Invalid(error.to_string())
}
fn runtime(error: impl std::fmt::Display) -> Error {
    Error::Runtime(error.to_string())
}
fn model_literal(literal: &Literal) -> Result<ModelLiteral> {
    ModelLiteral::typed(
        literal.value(),
        literal.datatype().as_str().parse().map_err(invalid)?,
    )
    .map_err(invalid)
}
fn number(
    graph: &(impl GraphRead + ?Sized),
    node: &Term,
    name: &str,
) -> Result<Option<RuleNumber>> {
    one(graph, node, name)?
        .map(|value| match value {
            Term::Literal(value) => {
                RuleNumber::try_from_literal(model_literal(&value)?).map_err(invalid)
            }
            _ => Err(Error::Invalid(format!(
                "sh:{name} requires an integer or decimal"
            ))),
        })
        .transpose()
}
fn checked_boolean(
    graph: &(impl GraphRead + ?Sized),
    node: &Term,
    name: &str,
) -> Result<Option<bool>> {
    one(graph, node, name)?
        .map(|value| match value {
            Term::Literal(value) if value.datatype() == iri(XSD, "boolean").as_ref() => {
                match value.value() {
                    "true" | "1" => Ok(true),
                    "false" | "0" => Ok(false),
                    _ => Err(Error::Invalid(format!("Invalid sh:{name} boolean"))),
                }
            }
            _ => Err(Error::Invalid(format!("sh:{name} requires a boolean"))),
        })
        .transpose()
}

struct Backend<'a, G: ?Sized> {
    base: &'a G,
    queries: &'a [NativeQuery],
    cancelled: &'a AtomicBool,
    inferred: Store,
    pending: Store,
}
impl<G: GraphRead + Sync + ?Sized> RuleBackend for Backend<'_, G> {
    type Rule = usize;
    type Snapshot = ReadSnapshot;
    type Error = Error;

    async fn snapshot(&mut self) -> Result<ReadSnapshot> {
        Ok(self.inferred.read_snapshot())
    }
    async fn begin_layer(&mut self, _: &[Rule<usize>], _: &mut Work) -> Result<()> {
        Ok(())
    }
    async fn finish_layer(&mut self, _: &[Rule<usize>], _: &mut Work) -> Result<()> {
        Ok(())
    }
    async fn finish(&mut self, _: &mut Work) -> Result<()> {
        Ok(())
    }
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    async fn execute(
        &mut self,
        rule: &usize,
        snapshot: &ReadSnapshot,
        _: u64,
        work: &mut Work,
    ) -> Result<()> {
        let view = AttemptView {
            base: self.base,
            inferred: snapshot,
            work: Mutex::new(work),
            cancelled: self.cancelled,
        };
        view.charge()?;
        let functions = Functions::default();
        let result = self.queries[*rule]
            .prepare(&functions)
            .on_queryable_dataset(&view)
            .execute()?;
        let QueryResults::Graph(triples) = result else {
            return Err(Error::Invalid("SHACL rule did not return triples".into()));
        };
        for triple in triples {
            view.charge()?;
            let triple = triple?;
            self.pending
                .insert(&Quad::new(
                    triple.subject,
                    triple.predicate,
                    triple.object,
                    GraphName::DefaultGraph,
                ))
                .map_err(runtime)?;
        }
        Ok(())
    }
    async fn merge_phase(&mut self, work: &mut Work) -> Result<u64> {
        let mut count = 0;
        for quad in self.pending.iter() {
            work.charge().map_err(runtime)?;
            if self.is_cancelled() {
                return Err(Error::SelectedSourceInterrupted);
            }
            let quad = quad.map_err(runtime)?;
            let present = self
                .base
                .matching_quads(
                    Some(quad.subject.as_ref().into()),
                    Some(quad.predicate.as_ref().into()),
                    Some(quad.object.as_ref()),
                    Some(quad.graph_name.as_ref()),
                )
                .next()
                .transpose()?
                .is_some();
            if !present && !self.inferred.contains(&quad).map_err(runtime)? {
                self.inferred.insert(&quad).map_err(runtime)?;
                count += 1;
            }
        }
        self.pending.clear().map_err(runtime)?;
        Ok(count)
    }
}

/// Borrow the pinned base and an MVCC inference snapshot. Neither source is copied.
struct AttemptView<'a, G: ?Sized> {
    base: &'a G,
    inferred: &'a ReadSnapshot,
    work: Mutex<&'a mut Work>,
    cancelled: &'a AtomicBool,
}
impl<G: ?Sized> AttemptView<'_, G> {
    fn charge(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(Error::SelectedSourceInterrupted);
        }
        self.work
            .lock()
            .map_err(|_| Error::Runtime("SHACL budget mutex poisoned".into()))?
            .charge()
            .map_err(runtime)
    }
}
impl<'view, G: GraphRead + ?Sized> GraphRead for AttemptView<'view, G> {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        None
    }
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        None
    }
    fn boolean_object_state(
        &self,
        _: &GeneralizedQuad,
    ) -> Result<Option<crate::BuiltinBooleanState>> {
        Ok(None)
    }
    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, 'view, G> {
        let inferred = self
            .inferred
            .matching_quads(subject, predicate, object, graph)
            .filter_map(|quad| match quad {
                Err(error) => Some(Err(error)),
                Ok(quad) => match self
                    .base
                    .matching_quads(
                        Some(quad.subject.as_ref()),
                        Some(quad.predicate.as_ref()),
                        Some(quad.object.as_ref()),
                        Some(quad.graph_name.as_ref()),
                    )
                    .next()
                    .transpose()
                {
                    Err(error) => Some(Err(error)),
                    Ok(None) => Some(Ok(quad)),
                    Ok(Some(_)) => None,
                },
            });
        let initial = self.charge().err().map(Err).into_iter();
        initial.chain(
            self.base
                .matching_quads(subject, predicate, object, graph)
                .chain(inferred)
                .map(|quad| {
                    self.charge()?;
                    quad
                }),
        )
    }
    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        // Inferred output is confined to default graph; base owns graph existence.
        self.base.named_graphs().map(|graph| {
            self.charge()?;
            graph
        })
    }
    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        self.charge()?;
        self.base.contains_named_graph(graph)
    }
}
