use oxigraph::model::Dataset;
use oxigraph::sparql::CancellationToken;
use oxigraph::store::Transaction;
use pyshacl_turbo_engine::{CompiledShapes, Options};
use std::ops::Range;
use std::sync::Arc;
use turbo_rdf_io::{Declarations, DocumentParser, RdfSyntax};

use crate::document::Document;
use crate::rdf12::Nesting;
use crate::{Error, Result};

use super::functions::Functions;
use super::output::{QueryOutput, SERVICE, dump, prepare_query, query_output};
use super::pattern::{self, Pattern};
use super::service::{self, Question, ServiceUpdate};
use super::typed::{self, QuadInput, TermTuple};
use super::update::{UpdateScope, execute_update};

pub(super) enum Operation {
    BeginChanges,
    ExpandRules {
        shapes: Arc<CompiledShapes>,
        options: Options,
        graph: Option<oxigraph::model::GraphName>,
        ontology: Option<Arc<Dataset>>,
        inference: Option<Box<crate::shacl::InferenceStage>>,
    },
    ValidateInferred {
        shapes: Arc<CompiledShapes>,
        options: Options,
        inplace: bool,
        graph: Option<oxigraph::model::GraphName>,
        ontology: Option<Arc<Dataset>>,
        inference: Box<crate::shacl::InferenceStage>,
    },
    Validate {
        shapes: Arc<CompiledShapes>,
        options: Options,
        inplace: bool,
        graph: Option<oxigraph::model::GraphName>,
        ontology: Option<Arc<Dataset>>,
    },
    InsertTerms(Box<QuadInput>),
    ImportBatch(super::import::Batch),
    Remove(String),
    Match(String),
    MatchContexts(String),
    Count(String),
    QueryGraph(String, String, Option<String>, Functions),
    QueryPrepared(String, Option<String>, bool, Option<String>),
    LoadGraph {
        source: Document,
        format: RdfSyntax,
        base: Option<String>,
        graph: String,
    },
    Graphs,
    ForkGraph(Option<String>, super::fork::Placement),
    ContainsGraph(TermTuple),
    GraphLen(Option<TermTuple>),
    Graph(String, bool),
    Len,
    Load {
        source: Document,
        format: RdfSyntax,
        base: Option<String>,
    },
    Update(String, Option<String>, Functions),
    UpdateGraph(String, String, Option<String>, Functions),
    UpdateUnion(String, Option<String>, Functions),
    UpdatePart(super::update::Part, Functions),
    ServiceRows(Question, Functions),
    ServiceQuery(Question, &'static str, Functions),
    ServicesAreCurrent(Box<ServiceUpdate>, Functions),
    ServiceUpdate(Box<ServiceUpdate>, Range<usize>, Functions),
    Infer(String, Option<String>, crate::inference::InferenceRequest),
    InferGraph {
        mode: String,
        source: Option<String>,
        destination: String,
        request: crate::inference::InferenceRequest,
    },
    Query(String, bool, Option<String>, Functions),
    Dump(RdfSyntax),
    DumpGraphNt(Option<TermTuple>),
    Rdf12Terms(Option<String>),
    CanonicalForm(
        crate::canonical::CanonicalScope,
        crate::canonical::TermIdentity,
    ),
}

pub(super) enum Reply {
    ChangeBatch(Box<(Vec<oxigraph::store::LexicalQuad>, bool)>),
    CommittedChanges(Box<oxigraph::store::CommittedChanges>),
    StagedRules(
        Box<(
            super::shacl_inference::RuleOutput,
            super::shacl::ValidationDelta,
        )>,
    ),
    PreparedRules(Box<(super::shacl_inference::RuleOutput, u64)>),
    Validation(Box<crate::shacl::Report>),
    StagedValidation(Box<(crate::shacl::Report, super::shacl::ValidationDelta)>),
    PreparedValidation(Box<(crate::shacl::Report, u64)>),
    Done,
    Needs(super::update::Needs),
    Warnings(Vec<String>),
    Store(oxigraph::store::Store),
    Bool(bool),
    Count(usize),
    Text(String),
    GraphNt(super::output::GraphNtOutput),
    Rdf12Terms(super::output::Rdf12Terms),
    Canonical(Box<crate::canonical::CanonicalForm>),
    Query(String, super::output::QueryOutput),
    Rows(Vec<Vec<oxigraph::model::Term>>),
    Inference(crate::inference::InferenceOutcome),
}

impl Reply {
    /// What the document of a `Load` had that was ignored.
    pub(super) fn into_warnings(self) -> Vec<String> {
        match self {
            Self::Warnings(warnings) => warnings,
            _ => unreachable!("native load reply type"),
        }
    }
}

impl Operation {
    // Exhaustive classification: adding an operation requires an explicit mutation policy.
    pub fn mutates(&self) -> bool {
        match self {
            Self::InsertTerms(_)
            | Self::ImportBatch(_)
            | Self::Remove(_)
            | Self::LoadGraph { .. }
            | Self::Graph(_, _)
            | Self::Load { .. }
            | Self::Update(..)
            | Self::UpdateGraph(..)
            | Self::UpdateUnion(..)
            | Self::UpdatePart(..)
            | Self::ServiceUpdate(..)
            | Self::Infer(..)
            | Self::InferGraph { .. } => true,
            Self::ExpandRules { .. }
            | Self::BeginChanges
            | Self::Validate { .. }
            | Self::ValidateInferred { .. }
            | Self::Match(_)
            | Self::MatchContexts(_)
            | Self::Count(_)
            | Self::QueryGraph(..)
            | Self::Graphs
            | Self::ForkGraph(..)
            | Self::ContainsGraph(_)
            | Self::GraphLen(_)
            | Self::Len
            | Self::Query(..)
            | Self::QueryPrepared(..)
            | Self::ServiceRows(..)
            | Self::ServiceQuery(..)
            | Self::ServicesAreCurrent(..)
            | Self::Dump(_)
            | Self::DumpGraphNt(_)
            | Self::Rdf12Terms(_)
            | Self::CanonicalForm(..) => false,
        }
    }

    fn stop_signal(&self) -> Option<CancellationToken> {
        match self {
            Self::Query(.., functions)
            | Self::QueryGraph(.., functions)
            | Self::Update(.., functions)
            | Self::UpdateGraph(.., functions)
            | Self::UpdateUnion(.., functions)
            | Self::UpdatePart(.., functions)
            | Self::ServiceRows(.., functions)
            | Self::ServiceQuery(.., functions)
            | Self::ServicesAreCurrent(.., functions)
            | Self::ServiceUpdate(.., functions) => functions.stop_signal(),
            _ => None,
        }
    }

    /// The evaluation looks at the stop signal only when it reads data. So an operation whose
    /// function raised at the last row must fail here, before a commit.
    pub fn execute(self, transaction: &mut Transaction<'_>) -> Result<Reply> {
        let stop = self.stop_signal();
        let reply = match self.evaluate(transaction) {
            // An error would end an open transaction.
            Err(Error::AsksServices) => {
                Reply::Query(SERVICE.into(), QueryOutput::Text(String::new()))
            }
            reply => reply?,
        };
        if stop.is_some_and(|stop| stop.is_cancelled()) {
            return Err(Error::Runtime("A registered function raised".into()));
        }
        Ok(reply)
    }

    fn evaluate(self, transaction: &mut Transaction<'_>) -> Result<Reply> {
        match self {
            Self::BeginChanges => transaction
                .begin_memory_changes()
                .map(|()| Reply::Done)
                .map_err(runtime),
            Self::ExpandRules {
                shapes,
                options,
                graph,
                ontology,
                inference,
            } => super::shacl_rules::expand(
                transaction,
                &shapes,
                options,
                graph,
                super::shacl_inference::Preparation {
                    ontology: ontology.as_deref(),
                    inference: inference.map(|stage| *stage),
                },
            ),
            Self::ValidateInferred {
                shapes,
                options,
                inplace,
                graph,
                ontology,
                inference,
            } => super::shacl_inference::validate(
                &*transaction,
                &shapes,
                options,
                inplace,
                graph,
                super::shacl_inference::Preparation {
                    ontology: ontology.as_deref(),
                    inference: Some(*inference),
                },
            )
            .map(|output| Reply::StagedValidation(Box::new(output))),
            Self::Validate {
                shapes,
                options,
                inplace,
                graph,
                ontology,
            } => super::shacl_inference::validate(
                &*transaction,
                &shapes,
                options,
                inplace,
                graph,
                super::shacl_inference::Preparation {
                    ontology: ontology.as_deref(),
                    inference: None,
                },
            )
            .map(|output| Reply::StagedValidation(Box::new(output))),
            Self::Count(source) => {
                let pattern = Pattern::parse(&source)?;
                pattern
                    .count(
                        |graph| transaction.graph_len(graph).map_err(runtime),
                        || {
                            transaction.generalized_quads_for_pattern(
                                pattern.subject.as_ref().map(|v| v.as_ref()),
                                pattern.predicate.as_ref().map(|v| v.as_ref()),
                                pattern.object.as_ref().map(|v| v.as_ref()),
                                pattern.graph.as_ref().map(|v| v.as_ref()),
                            )
                        },
                    )
                    .map(Reply::Count)
            }
            Self::LoadGraph {
                source,
                format,
                base,
                graph,
            } => {
                // RDFLib parses a dataset document into a Graph's store: default-graph
                // statements land in the Graph, named graphs in their own contexts.
                let mut parser = DocumentParser::new(format)
                    .with_base_iri(base.as_deref())
                    .with_default_graph(pattern::graph(&graph)?);
                // RDFLib's JSON-LD parser retains supplied blank IDs. Other document
                // syntaxes scope their blank labels to each parse operation.
                if format != RdfSyntax::JsonLd {
                    parser = parser.rename_blank_nodes();
                }
                let found = load(parser, format, &source, transaction)?;
                serde_json::to_string(&(found.prefixes, found.warnings))
                    .map(Reply::Text)
                    .map_err(runtime)
            }
            Self::ForkGraph(graph, placement) => {
                super::fork::fork(transaction, graph, placement).map(Reply::Store)
            }
            Self::Graphs => {
                let graphs = transaction
                    .named_graphs()
                    .map(|graph| graph.map(|g| g.to_string()))
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(runtime)?;
                serde_json::to_string(&graphs)
                    .map(Reply::Text)
                    .map_err(runtime)
            }
            Self::ContainsGraph(source) => transaction
                .contains_named_graph(&typed::graph_name(source)?)
                .map(Reply::Bool)
                .map_err(runtime),
            Self::GraphLen(source) => transaction
                .graph_len(typed::graph(source)?.as_ref())
                .map(Reply::Count)
                .map_err(runtime),
            Self::Graph(source, remove) => {
                let graph = named_graph(&source)?;
                if remove {
                    transaction.remove_named_graph(&graph).map_err(runtime)?;
                } else {
                    transaction.insert_named_graph(&graph);
                }
                Ok(Reply::Done)
            }
            Self::InsertTerms(input) => {
                transaction.insert_generalized(&input.quad()?);
                Ok(Reply::Done)
            }
            Self::ImportBatch(batch) => batch.insert(transaction).map(|()| Reply::Done),
            Self::Remove(source) => {
                let pattern = Pattern::parse(&source)?;
                let quads = transaction
                    .generalized_quads_for_pattern(
                        pattern.subject.as_ref().map(|v| v.as_ref()),
                        pattern.predicate.as_ref().map(|v| v.as_ref()),
                        pattern.object.as_ref().map(|v| v.as_ref()),
                        pattern.graph.as_ref().map(|v| v.as_ref()),
                    )
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(runtime)?;
                for quad in quads {
                    transaction.remove_generalized(&quad);
                }
                Ok(Reply::Done)
            }
            Self::Match(source) => {
                let pattern = Pattern::parse(&source)?;
                pattern::output(transaction.generalized_quads_for_pattern(
                    pattern.subject.as_ref().map(|v| v.as_ref()),
                    pattern.predicate.as_ref().map(|v| v.as_ref()),
                    pattern.object.as_ref().map(|v| v.as_ref()),
                    pattern.graph.as_ref().map(|v| v.as_ref()),
                ))
                .map(Reply::Text)
            }
            Self::MatchContexts(source) => {
                let pattern = Pattern::parse(&source)?;
                let selected = transaction
                    .generalized_quads_for_pattern(
                        pattern.subject.as_ref().map(|v| v.as_ref()),
                        pattern.predicate.as_ref().map(|v| v.as_ref()),
                        pattern.object.as_ref().map(|v| v.as_ref()),
                        pattern.graph.as_ref().map(|v| v.as_ref()),
                    )
                    .unique_spo();
                let mut rows = Vec::new();
                // This existing transaction transport owns only requested output.
                // Selection and context expansion execute on the same writer.
                for statement in selected {
                    let statement = statement.map_err(runtime)?;
                    for quad in transaction.generalized_quads_for_pattern(
                        Some(statement.subject.as_ref()),
                        Some(statement.predicate.as_ref()),
                        Some(statement.object.as_ref()),
                        None,
                    ) {
                        rows.push(quad);
                    }
                }
                pattern::output(rows.into_iter()).map(Reply::Text)
            }
            Self::QueryPrepared(source, graph, union, bindings) => {
                let bindings = super::bindings::InitialBindings::parse(bindings.as_deref())?;
                let (mut query, kind) = super::prepared::prepare(&source, union, bindings.names())?;
                if let Some(graph) = graph
                    && query.dataset().is_default_dataset()
                {
                    query
                        .dataset_mut()
                        .set_default_graph(vec![pattern::graph(&graph)?]);
                }
                let query = bindings.apply(query)?;
                let (kind, output) =
                    query_output(query.on_transaction(transaction).execute()?, kind)?;
                Ok(Reply::Query(kind, output))
            }
            Self::QueryGraph(source, graph, bindings, functions) => {
                let (mut query, kind) =
                    prepare_query(&source, false, bindings.is_some(), functions.evaluator())?;
                if query.dataset().is_default_dataset() {
                    query
                        .dataset_mut()
                        .set_default_graph(vec![pattern::graph(&graph)?]);
                }
                let query = super::bindings::apply(query, bindings.as_deref())?;
                let results = query.on_transaction(transaction).execute()?;
                let (kind, output) = query_output(results, kind)?;
                Ok(Reply::Query(kind, output))
            }
            Self::Len => transaction.len().map(Reply::Count).map_err(runtime),
            Self::Load {
                source,
                format,
                base,
            } => {
                let parser = DocumentParser::new(format)
                    .with_base_iri(base.as_deref())
                    .rename_blank_nodes();
                let found = load(parser, format, &source, transaction)?;
                Ok(Reply::Warnings(found.warnings))
            }
            Self::InferGraph {
                mode,
                source,
                destination,
                request,
            } => {
                if !crate::inference::supports_mode(&mode) {
                    return Err(Error::Invalid(format!("Unknown inference mode: {mode}")));
                }
                crate::inference::scoped::expand(
                    transaction,
                    &mode,
                    source.as_deref().map(pattern::graph).transpose()?,
                    pattern::graph(&destination)?,
                    request,
                )
                .map(Reply::Inference)
            }
            Self::Infer(mode, destination, request) => {
                if !crate::inference::supports_mode(&mode) {
                    return Err(Error::Invalid(format!("Unknown inference mode: {mode}")));
                }
                let destination = destination
                    .map(oxigraph::model::NamedNode::new)
                    .transpose()
                    .map_err(invalid)?
                    .map_or(oxigraph::model::GraphName::DefaultGraph, Into::into);
                crate::inference::expand_transaction(transaction, &mode, destination, request)
                    .map(Reply::Inference)
            }
            Self::Update(source, bindings, functions) => execute_update(
                transaction,
                source,
                bindings,
                UpdateScope::Default,
                functions,
            ),
            Self::UpdateUnion(source, bindings, functions) => {
                execute_update(transaction, source, bindings, UpdateScope::Union, functions)
            }
            Self::UpdateGraph(source, graph, bindings, functions) => {
                let graph = UpdateScope::Graph(pattern::graph(&graph)?);
                execute_update(transaction, source, bindings, graph, functions)
            }
            Self::ServiceRows(question, functions) => {
                let query = question.prepare(functions);
                service::rows(query.on_transaction(transaction).execute()?).map(Reply::Rows)
            }
            Self::ServiceQuery(question, kind, functions) => {
                let query = question.prepare(functions);
                let (kind, output) =
                    query_output(query.on_transaction(transaction).execute()?, kind)?;
                Ok(Reply::Query(kind, output))
            }
            Self::ServicesAreCurrent(update, functions) => {
                update.is_current(transaction, &functions).map(Reply::Bool)
            }
            Self::ServiceUpdate(update, range, functions) => update
                .execute(transaction, range, functions)
                .map(|()| Reply::Done),
            Self::UpdatePart(part, functions) => {
                part.execute(transaction, functions).map(|()| Reply::Done)
            }
            Self::Query(source, union, bindings, functions) => {
                let (query, kind) =
                    prepare_query(&source, union, bindings.is_some(), functions.evaluator())?;
                let query = super::bindings::apply(query, bindings.as_deref())?;
                let results = query.on_transaction(transaction).execute()?;
                let (kind, output) = query_output(results, kind)?;
                Ok(Reply::Query(kind, output))
            }
            Self::Dump(format) => dump(transaction.iter(), format).map(Reply::Text),
            Self::Rdf12Terms(graph) => {
                let graph = graph.as_deref().map(pattern::graph).transpose()?;
                let graph = graph.as_ref().map(|graph| graph.as_ref());
                super::output::rdf12_terms(
                    transaction.generalized_quads_for_pattern(None, None, None, graph),
                )
                .map(Reply::Rdf12Terms)
            }
            Self::DumpGraphNt(graph) => {
                let graph = typed::graph(graph)?;
                super::output::dump_graph_nt(transaction.generalized_quads_for_pattern(
                    None,
                    None,
                    None,
                    Some(graph.as_ref()),
                ))
                .map(Reply::GraphNt)
            }
            Self::CanonicalForm(scope, identity) => crate::canonical::CanonicalForm::collect(
                transaction.generalized_quads_for_pattern(None, None, None, scope.pattern()),
                &scope,
                identity,
            )
            .map(|form| Reply::Canonical(Box::new(form))),
        }
    }
}

/// Add the statements of a document to the pending transaction.
fn load(
    parser: DocumentParser<'_>,
    format: RdfSyntax,
    source: &Document,
    transaction: &mut Transaction<'_>,
) -> Result<Declarations> {
    if format == RdfSyntax::N3 {
        return source.parse_generalized(parser, |quad| {
            Nesting::check_term(quad.object)?;
            transaction.insert_generalized(quad);
            Ok(())
        });
    }
    source.parse(parser, |quad| {
        Nesting::check_quad(quad)?;
        transaction.insert(quad);
        Ok(())
    })
}

pub(super) fn named_graph(source: &str) -> Result<oxigraph::model::NamedOrBlankNode> {
    match pattern::graph(source)? {
        oxigraph::model::GraphName::NamedNode(node) => Ok(node.into()),
        oxigraph::model::GraphName::BlankNode(node) => Ok(node.into()),
        oxigraph::model::GraphName::DefaultGraph => {
            Err(Error::Invalid("Named graph required".into()))
        }
    }
}

pub(super) fn invalid(error: impl std::fmt::Display) -> Error {
    Error::Invalid(error.to_string())
}

pub(super) fn runtime(error: impl std::fmt::Display) -> Error {
    Error::Runtime(error.to_string())
}
