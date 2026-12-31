#![cfg_attr(doc, doc = include_str!("../README.md"))]
#![doc(test(attr(deny(warnings))))]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_favicon_url = "https://raw.githubusercontent.com/oxigraph/oxigraph/main/logo.svg")]
#![doc(html_logo_url = "https://raw.githubusercontent.com/oxigraph/oxigraph/main/logo.svg")]

#[cfg(all(test, feature = "exact-custom-function-terms"))]
mod aggregate_term_tests;
mod big_number;
mod construct_cache;
mod construct_projection;
#[cfg(test)]
mod construct_tests;
mod dataset;
mod error;
mod eval;
#[cfg(test)]
mod exists_subquery_tests;
mod expression;
#[cfg(test)]
mod inference_construct_stats_tests;
#[cfg(test)]
mod inference_construct_tests;
#[cfg(test)]
mod join_tests;
mod model;
#[cfg(test)]
mod order_tests;
mod outer_row;
#[cfg(test)]
mod path_tests;
#[cfg(feature = "cached-query-plans")]
mod plan_cache;
mod service;
mod source_identity;
mod term_constructors;
mod update;
mod used_names;

mod prepared_algebra;
pub use crate::construct_projection::InferenceProjection;
#[cfg(feature = "sparql-12")]
pub use crate::dataset::ExpressionTriple;
pub use crate::dataset::{
    ExpressionTerm, InternalQuad, QueryableDataset, ScopedCustomFunction, TermCow,
};
pub use crate::error::QueryEvaluationError;
pub use crate::eval::{CancellationToken, ConstructTerm as InferenceTerm};
use crate::eval::{EvalNodeWithStats, PlanningClock, SimpleEvaluator};
use crate::expression::{
    CustomFunctionRegistry, ExpressionEvaluatorContext, build_expression_evaluator,
};
pub use crate::model::{QueryResults, QuerySolution, QuerySolutionIter, QueryTripleIter};
use crate::service::ServiceHandlerRegistry;
use crate::term_constructors::BlankNodes;
pub use crate::service::{DefaultServiceHandler, ServiceHandler};
pub use crate::source_identity::implementation_fingerprint;
pub use crate::update::{DeleteInsertIter, DeleteInsertQuad};
use json_event_parser::{JsonEvent, WriterJsonSerializer};
use oxiri::Iri;
use oxrdf::{GraphName, Literal, NamedNode, NamedOrBlankNode, Term, Variable};
use oxsdatatypes::{DateTime, DayTimeDuration, Float};
pub use prepared_algebra::RdfLibPreparedAlgebra;
use spargebra::Query;
use spargebra::algebra::QueryDataset;
use spargebra::term::{GroundQuadPattern, QuadPattern};
#[cfg(not(feature = "cached-query-plans"))]
use sparopt::Optimizer;
use sparopt::algebra::GraphPattern;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::{fmt, io};

/// Evaluates a query against a given [RDF dataset](https://www.w3.org/TR/rdf11-concepts/#dfn-rdf-dataset)
///
/// To adapt this software to work on your own RDF dataset, you need to implement the [`QueryableDataset`] trait.
///
/// ```
/// use oxrdf::{Dataset, GraphName, NamedNode, Quad};
/// use spareval::{QueryEvaluator, QueryResults};
/// use spargebra::SparqlParser;
///
/// let ex = NamedNode::new("http://example.com")?;
/// let dataset = Dataset::from_iter([Quad::new(
///     ex.clone(),
///     ex.clone(),
///     ex.clone(),
///     GraphName::DefaultGraph,
/// )]);
/// let query = SparqlParser::new().parse_query("SELECT * WHERE { ?s ?p ?o }")?;
/// let evaluator = QueryEvaluator::new();
/// let results = evaluator.prepare(&query).execute(&dataset)?;
/// if let QueryResults::Solutions(solutions) = results {
///     let solutions = solutions.collect::<Result<Vec<_>, _>>()?;
///     assert_eq!(solutions.len(), 1);
///     assert_eq!(solutions[0]["s"], ex.into());
/// }
/// # Result::<_, Box<dyn std::error::Error>>::Ok(())
/// ```
#[derive(Clone, Default)]
pub struct QueryEvaluator {
    service_handler: ServiceHandlerRegistry,
    custom_functions: CustomFunctionRegistry,
    custom_aggregate_functions: CustomAggregateFunctionRegistry,
    without_optimizations: bool,
    run_stats: bool,
    cancellation_token: Option<CancellationToken>,
    initial_bindings: Option<Arc<HashMap<Variable, Term>>>,
    prepared_algebra: Option<Arc<RdfLibPreparedAlgebra>>,
    rdflib_exists_conditions: bool,
}

impl QueryEvaluator {
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Select an owned prepared RDFLib plan with explicit supplied metadata.
    /// Execution rejects a different source tree instead of reanalysing it.
    #[must_use]
    pub fn with_rdflib_prepared_algebra(mut self, algebra: RdfLibPreparedAlgebra) -> Self {
        self.prepared_algebra = Some(Arc::new(algebra));
        self.initial_bindings
            .get_or_insert_with(|| Arc::new(HashMap::new()));
        self
    }

    /// Set RDFLib-compatible initial bindings, including hidden query variables.
    /// Enables context semantics even for an empty mapping. Unused parameters
    /// do not extend projections; projected bindings may be replaced by BIND.
    /// This does not change the existing strict substitution API.
    #[must_use]
    pub fn with_initial_bindings(
        mut self,
        bindings: impl IntoIterator<Item = (Variable, Term)>,
    ) -> Self {
        let bindings: HashMap<_, _> = bindings.into_iter().collect();
        self.initial_bindings = Some(Arc::new(bindings));
        self
    }

    /// Hide a value from outside `EXISTS` from the conditions of a subquery that does not return
    /// its variable, as RDFLib does. By default conditions see it (SPARQL 1.1, 18.6). Patterns
    /// see it in both cases.
    #[must_use]
    pub fn with_rdflib_exists_conditions(mut self) -> Self {
        self.rdflib_exists_conditions = true;
        self
    }

    fn prepare_pattern(
        &self,
        pattern: &spargebra::algebra::GraphPattern,
        substitutions: &HashMap<Variable, Term>,
    ) -> Arc<GraphPattern> {
        if let Some(algebra) = &self.prepared_algebra {
            return Arc::clone(&algebra.pattern);
        }
        // RDFLib initial bindings make nested projections correlated and BIND
        // replacement order-sensitive. SPARQL join reordering assumes the
        // uncorrelated, conflict-rejecting algebra and is not valid in this mode.
        if self.initial_bindings.is_some() {
            return Arc::new(if self.without_optimizations {
                GraphPattern::from_rdflib_algebra_unoptimized(pattern)
            } else {
                GraphPattern::from_rdflib_algebra(pattern)
            });
        }
        if self.without_optimizations {
            return Arc::new(GraphPattern::from(pattern));
        }
        let bound_variables = substitutions.keys().cloned().collect::<Vec<_>>();
        #[cfg(feature = "cached-query-plans")]
        {
            plan_cache::prepare(pattern, bound_variables)
        }
        #[cfg(not(feature = "cached-query-plans"))]
        {
            Arc::new(Optimizer::optimize_graph_pattern_with_bound_variables(
                GraphPattern::from(pattern),
                bound_variables,
            ))
        }
    }

    /// Prepare the SPARQL query to be executed.
    pub fn prepare<'a>(&'a self, query: &'a Query) -> PreparedQuery<'a> {
        let dataset = query.dataset().cloned().map(Into::into).unwrap_or_default();
        PreparedQuery {
            evaluator: self,
            query,
            dataset,
            substitutions: HashMap::new(),
        }
    }

    /// Execute the SPARQL query against the given dataset.
    ///
    /// Note that this evaluator does not handle the `FROM` and `FROM NAMED` part of the query.
    /// You must select the proper dataset before using this struct.
    #[deprecated(since = "0.2.1", note = "Use prepare instead")]
    #[expect(deprecated)]
    pub fn execute<'a>(
        &self,
        dataset: impl QueryableDataset<'a>,
        query: &Query,
    ) -> Result<QueryResults<'a>, QueryEvaluationError> {
        self.execute_with_substituted_variables(dataset, query, [])
    }

    /// Executes a SPARQL query while substituting some variables with the given values.
    ///
    /// Substitution follows [RDF-dev SEP-0007](https://github.com/w3c/sparql-dev/blob/main/SEP/SEP-0007/sep-0007.md).
    ///
    /// ```
    /// # #![expect(deprecated)]
    /// use oxrdf::{Dataset, GraphName, NamedNode, Quad, Variable};
    /// use spareval::{QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let ex = NamedNode::new("http://example.com")?;
    /// let dataset = Dataset::from_iter([Quad::new(
    ///     ex.clone(),
    ///     ex.clone(),
    ///     ex.clone(),
    ///     GraphName::DefaultGraph,
    /// )]);
    /// let query = SparqlParser::new().parse_query("SELECT * WHERE { ?s ?p ?o }")?;
    /// let results = QueryEvaluator::new().execute_with_substituted_variables(
    ///     &dataset,
    ///     &query,
    ///     [(Variable::new("s")?, ex.clone().into())],
    /// );
    /// if let QueryResults::Solutions(solutions) = results? {
    ///     let solutions = solutions.collect::<Result<Vec<_>, _>>()?;
    ///     assert_eq!(solutions.len(), 1);
    ///     assert_eq!(solutions[0]["s"], ex.into());
    /// }
    /// # Result::<_, Box<dyn std::error::Error>>::Ok(())
    /// ```
    #[deprecated(since = "0.2.1", note = "Use prepare instead")]
    #[expect(deprecated)]
    pub fn execute_with_substituted_variables<'a>(
        &self,
        dataset: impl QueryableDataset<'a>,
        query: &Query,
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> Result<QueryResults<'a>, QueryEvaluationError> {
        self.explain_with_substituted_variables(dataset, query, substitutions)
            .0
    }

    #[deprecated(since = "0.2.1", note = "Use prepare instead")]
    #[expect(deprecated)]
    pub fn explain<'a>(
        &self,
        dataset: impl QueryableDataset<'a>,
        query: &Query,
    ) -> (
        Result<QueryResults<'a>, QueryEvaluationError>,
        QueryExplanation,
    ) {
        self.explain_with_substituted_variables(dataset, query, [])
    }

    #[deprecated(since = "0.2.1", note = "Use prepare instead")]
    pub fn explain_with_substituted_variables<'a>(
        &self,
        dataset: impl QueryableDataset<'a>,
        query: &Query,
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> (
        Result<QueryResults<'a>, QueryEvaluationError>,
        QueryExplanation,
    ) {
        let mut prepared = PreparedQuery {
            evaluator: self,
            query,
            dataset: QueryDatasetSpecification::new(),
            substitutions: HashMap::new(),
        };
        for (variable, term) in substitutions {
            prepared = prepared.substitute_variable(variable, term);
        }
        prepared.explain(dataset)
    }

    /// Use a given [`ServiceHandler`] to execute [SPARQL 1.1 Federated Query](https://www.w3.org/TR/sparql11-federated-query/) SERVICE calls.
    ///
    /// See [`ServiceHandler`] for an example.
    #[inline]
    #[must_use]
    pub fn with_service_handler(
        mut self,
        service_name: impl Into<NamedNode>,
        handler: impl ServiceHandler + 'static,
    ) -> Self {
        self.service_handler = self
            .service_handler
            .with_handler(service_name.into(), handler);
        self
    }

    /// Use a given [`DefaultServiceHandler`] to execute [SPARQL 1.1 Federated Query](https://www.w3.org/TR/sparql11-federated-query/) SERVICE calls if no explicit service handler is defined for the service.
    ///
    /// See [`DefaultServiceHandler`] for an example.
    #[inline]
    #[must_use]
    pub fn with_default_service_handler(
        mut self,
        handler: impl DefaultServiceHandler + 'static,
    ) -> Self {
        self.service_handler = self.service_handler.with_default_handler(handler);
        self
    }

    #[inline]
    #[must_use]
    pub fn has_default_service_handler(&self) -> bool {
        self.service_handler.has_default_handler()
    }

    /// Adds a custom SPARQL evaluation function.
    ///
    /// Example with a function serializing terms to N-Triples:
    /// ```
    /// use oxrdf::{Dataset, Literal, NamedNode};
    /// use spareval::{QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let evaluator = QueryEvaluator::new().with_custom_function(
    ///     NamedNode::new("http://www.w3.org/ns/formats/N-Triples")?,
    ///     |args| args.get(0).map(|t| Literal::from(t.to_string()).into()),
    /// );
    /// let query = SparqlParser::new()
    ///     .parse_query("SELECT (<http://www.w3.org/ns/formats/N-Triples>(1) AS ?nt) WHERE {}")?;
    /// if let QueryResults::Solutions(mut solutions) =
    ///     evaluator.prepare(&query).execute(&Dataset::new())?
    /// {
    ///     assert_eq!(
    ///         solutions.next().unwrap()?.get("nt"),
    ///         Some(&Literal::from("\"1\"^^<http://www.w3.org/2001/XMLSchema#integer>").into())
    ///     );
    /// }
    /// # Result::<_, Box<dyn std::error::Error>>::Ok(())
    /// ```
    #[inline]
    #[must_use]
    pub fn with_custom_function(
        mut self,
        name: NamedNode,
        evaluator: impl Fn(&[Term]) -> Option<Term> + Send + Sync + 'static,
    ) -> Self {
        self.custom_functions.insert(name, Arc::new(evaluator));
        self
    }

    /// Adds a custom SPARQL evaluation aggregate function.
    ///
    /// Note that it must also be given to the SPARQL parser using [`SparqlParser::with_custom_aggregate_function`](spargebra::SparqlParser::with_custom_aggregate_function).
    ///
    /// Example with a function doing concatenation:
    /// ```
    /// use oxrdf::{Dataset, Literal, NamedNode, Term};
    /// use spareval::{AggregateFunctionAccumulator, QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    /// use std::mem::take;
    ///
    /// struct ConcatAccumulator {
    ///     value: String,
    /// }
    ///
    /// impl AggregateFunctionAccumulator for ConcatAccumulator {
    ///     fn accumulate(&mut self, element: Term) {
    ///         if let Term::Literal(v) = element {
    ///             if !self.value.is_empty() {
    ///                 self.value.push(' ');
    ///             }
    ///             self.value.push_str(v.value());
    ///         }
    ///     }
    ///
    ///     fn finish(&mut self) -> Option<Term> {
    ///         Some(Literal::new_simple_literal(take(&mut self.value)).into())
    ///     }
    /// }
    ///
    /// let evaluator = QueryEvaluator::new().with_custom_aggregate_function(
    ///     NamedNode::new("http://example.com/concat")?,
    ///     || {
    ///         Box::new(ConcatAccumulator {
    ///             value: String::new(),
    ///         })
    ///     },
    /// );
    /// let query = SparqlParser::new()
    ///     .with_custom_aggregate_function(NamedNode::new("http://example.com/concat")?)
    ///     .parse_query(
    ///         "SELECT (<http://example.com/concat>(?v) AS ?r) WHERE { VALUES ?v { 1 2 3 } }",
    ///     )?;
    /// if let QueryResults::Solutions(mut solutions) =
    ///     evaluator.prepare(&query).execute(&Dataset::new())?
    /// {
    ///     assert_eq!(
    ///         solutions.next().unwrap()?.get("r"),
    ///         Some(&Literal::new_simple_literal("1 2 3").into())
    ///     );
    /// }
    /// # Result::<_, Box<dyn std::error::Error>>::Ok(())
    /// ```
    #[inline]
    #[must_use]
    pub fn with_custom_aggregate_function(
        mut self,
        name: NamedNode,
        evaluator: impl Fn() -> Box<dyn AggregateFunctionAccumulator + Send + Sync>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.custom_aggregate_functions
            .insert(name, Arc::new(evaluator));
        self
    }

    /// Disables query optimizations and runs the query as it is.
    #[inline]
    #[must_use]
    pub fn without_optimizations(mut self) -> Self {
        self.without_optimizations = true;
        self
    }

    /// Compute statistics during evaluation and fills them in the explanation tree.
    #[inline]
    #[must_use]
    pub fn compute_statistics(mut self) -> Self {
        self.run_stats = true;
        self
    }

    /// Inject a cancellation token to the SPARQL evaluation.
    ///
    /// Might be used to abort a query cleanly.
    ///
    /// ```
    /// use oxrdf::{Dataset, GraphName, NamedNode, Quad};
    /// use spareval::{CancellationToken, QueryEvaluationError, QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let ex = NamedNode::new("http://example.com")?;
    /// let dataset = Dataset::from_iter([Quad::new(
    ///     ex.clone(),
    ///     ex.clone(),
    ///     ex.clone(),
    ///     GraphName::DefaultGraph,
    /// )]);
    /// let query = SparqlParser::new().parse_query("SELECT * WHERE { ?s ?p ?o }")?;
    /// let cancellation_token = CancellationToken::new();
    /// let evaluator = QueryEvaluator::new().with_cancellation_token(cancellation_token.clone());
    /// let results = evaluator.prepare(&query).execute(&dataset)?;
    /// if let QueryResults::Solutions(mut solutions) = results {
    ///     cancellation_token.cancel(); // We cancel
    ///     assert!(matches!(
    ///         solutions.next().unwrap().unwrap_err(), // It's cancelled
    ///         QueryEvaluationError::Cancelled
    ///     ));
    /// }
    /// # Result::<_, Box<dyn std::error::Error>>::Ok(())
    /// ```
    #[must_use]
    pub fn with_cancellation_token(mut self, cancellation_token: CancellationToken) -> Self {
        self.cancellation_token = Some(cancellation_token);
        self
    }

    // Internal helper: evaluates a SPARQL expression to an ExpressionTerm against an empty dataset
    fn eval_expression_term_with_substitutions<'a>(
        &self,
        expression: &sparopt::algebra::Expression,
        substitutions: impl IntoIterator<Item = (&'a Variable, Term)>,
    ) -> Option<ExpressionTerm> {
        struct Context<'a> {
            now: Option<DateTime>,
            blank_nodes: Option<BlankNodes>,
            custom_functions: &'a CustomFunctionRegistry,
        }

        impl<'a> ExpressionEvaluatorContext<'a> for Context<'a> {
            type Term = Term;
            type Tuple = HashMap<&'a Variable, Term>;
            type Error = QueryEvaluationError;

            fn build_variable_lookup(
                &mut self,
                variable: &Variable,
            ) -> impl Fn(&HashMap<&'a Variable, Term>) -> Option<Term> + 'a {
                let variable = variable.clone();
                move |tuple| tuple.get(&variable).cloned()
            }

            fn build_is_variable_bound(
                &mut self,
                variable: &Variable,
            ) -> impl Fn(&HashMap<&'a Variable, Term>) -> bool + 'a {
                let variable = variable.clone();
                move |tuple| tuple.contains_key(&variable)
            }

            fn build_exists(
                &mut self,
                _: &GraphPattern,
            ) -> Result<impl Fn(&HashMap<&'a Variable, Term>) -> bool + 'a, QueryEvaluationError>
            {
                Err::<fn(&HashMap<&'a Variable, Term>) -> bool, _>(
                    QueryEvaluationError::Unexpected(
                        "EXISTS is not supported by the SPARQL expression evaluator".into(),
                    ),
                )
            }

            fn internalize_named_node(
                &mut self,
                term: &NamedNode,
            ) -> Result<Term, QueryEvaluationError> {
                Ok(term.clone().into())
            }

            fn internalize_literal(
                &mut self,
                term: &Literal,
            ) -> Result<Term, QueryEvaluationError> {
                Ok(term.clone().into())
            }

            fn build_internalize_expression_term(
                &mut self,
            ) -> impl Fn(ExpressionTerm) -> Option<Term> + 'a {
                |t| Some(t.into())
            }

            fn build_externalize_expression_term(
                &mut self,
            ) -> impl Fn(Term) -> Option<ExpressionTerm> + 'a {
                |t| Some(t.into())
            }

            #[cfg(feature = "exact-custom-function-terms")]
            fn build_internalize_term(&mut self) -> impl Fn(Term) -> Option<Term> + 'a {
                Some
            }

            #[cfg(feature = "exact-custom-function-terms")]
            fn build_externalize_term(&mut self) -> impl Fn(Term) -> Option<Term> + 'a {
                Some
            }

            fn now(&mut self) -> DateTime {
                *self.now.get_or_insert_with(DateTime::now)
            }

            fn blank_nodes(&mut self) -> BlankNodes {
                *self.blank_nodes.get_or_insert_with(BlankNodes::new)
            }

            fn base_iri(&mut self) -> Option<Arc<Iri<String>>> {
                None
            }

            fn custom_functions(&mut self) -> &CustomFunctionRegistry {
                self.custom_functions
            }
        }

        build_expression_evaluator(
            expression,
            &mut Context {
                now: None,
                blank_nodes: None,
                custom_functions: &self.custom_functions,
            },
        )
        .ok()?(&substitutions.into_iter().collect::<HashMap<_, _>>())
    }

    /// Evaluates a SPARQL expression against an empty dataset with optional variable substitutions.
    ///
    /// Returns the computed term or `None` if an error occurs or the expression is invalid.
    pub fn evaluate_expression<'a>(
        &self,
        expression: &sparopt::algebra::Expression,
        substitutions: impl IntoIterator<Item = (&'a Variable, Term)>,
    ) -> Option<Term> {
        self.eval_expression_term_with_substitutions(expression, substitutions)
            .map(Into::into)
    }

    /// Evaluates a SPARQL expression effective boolean value (EBV) against an empty dataset
    /// with optional variable substitutions.
    ///
    /// Returns the EBV or `None` if an error occurs or EBV is undefined for the result type.
    pub fn evaluate_effective_boolean_value_expression<'a>(
        &self,
        expression: &sparopt::algebra::Expression,
        substitutions: impl IntoIterator<Item = (&'a Variable, Term)>,
    ) -> Option<bool> {
        self.eval_expression_term_with_substitutions(expression, substitutions)?
            .effective_boolean_value()
    }

    /// Evaluates a SPARQL UPDATE DELETE/INSERT operation.
    ///
    /// Returns the list of quads to delete or insert.
    ///
    /// ```
    /// use oxrdf::{Dataset, GraphName, Literal, NamedNode, Quad};
    /// use spareval::{DeleteInsertQuad, QueryEvaluator};
    /// use spargebra::{GraphUpdateOperation, SparqlParser};
    ///
    /// let ex = NamedNode::new("http://example.com")?;
    /// let dataset = Dataset::from_iter([Quad::new(
    ///     ex.clone(),
    ///     ex.clone(),
    ///     Literal::from(0),
    ///     GraphName::DefaultGraph,
    /// )]);
    /// let update = SparqlParser::new().parse_update(
    ///     "DELETE { ?s ?p ?o } INSERT { ?s ?p ?o2 } WHERE { ?s ?p ?o BIND(?o +1 AS ?o2) }",
    /// )?;
    /// let GraphUpdateOperation::DeleteInsert {
    ///     delete,
    ///     insert,
    ///     pattern,
    ///     ..
    /// } = &update.operations[0]
    /// else {
    ///     unreachable!()
    /// };
    /// let results = QueryEvaluator::new()
    ///     .prepare_delete_insert(delete.clone(), insert.clone(), None, None, pattern)
    ///     .execute(&dataset)?
    ///     .collect::<Result<Vec<_>, _>>()?;
    /// assert_eq!(
    ///     results,
    ///     vec![
    ///         DeleteInsertQuad::Delete(Quad::new(
    ///             ex.clone(),
    ///             ex.clone(),
    ///             Literal::from(0),
    ///             GraphName::DefaultGraph,
    ///         )),
    ///         DeleteInsertQuad::Insert(Quad::new(
    ///             ex.clone(),
    ///             ex.clone(),
    ///             Literal::from(1),
    ///             GraphName::DefaultGraph,
    ///         ))
    ///     ]
    /// );
    /// # Result::<_, Box<dyn std::error::Error>>::Ok(())
    /// ```
    pub fn prepare_delete_insert<'a>(
        &'a self,
        delete: Vec<GroundQuadPattern>,
        insert: Vec<QuadPattern>,
        base_iri: Option<Iri<String>>,
        using: Option<QueryDataset>,
        pattern: &'a spargebra::algebra::GraphPattern,
    ) -> PreparedDeleteInsertUpdate<'a> {
        PreparedDeleteInsertUpdate {
            evaluator: self,
            pattern,
            delete,
            insert,
            base_iri,
            dataset: using.map(Into::into).unwrap_or_default(),
        }
    }

    fn simple_evaluator<'a, D: QueryableDataset<'a>>(
        &self,
        dataset: D,
        dataset_spec: QueryDatasetSpecification,
        base_iri: &Option<Iri<String>>,
        substitutions: &HashMap<Variable, Term>,
        explain: bool,
    ) -> Result<SimpleEvaluator<'a, D>, QueryEvaluationError> {
        SimpleEvaluator::new(
            dataset,
            base_iri.clone().map(Arc::new),
            Rc::new(self.service_handler.clone()),
            Rc::new(self.custom_functions.clone()),
            Rc::new(self.custom_aggregate_functions.clone()),
            self.cancellation_token.clone().unwrap_or_default(),
            dataset_spec,
            self.run_stats,
            explain,
        )?
        .with_initial_bindings(self.initial_bindings.clone())
        .with_rdflib_exists_conditions(self.rdflib_exists_conditions)
        .with_substitutions(substitutions)
    }
}

/// A prepared SPARQL query.
///
/// Allows customizing things like the evaluation dataset and substituting variables.
///
/// Usage example:
/// ```
/// use oxrdf::{Dataset, Literal, Variable};
/// use spareval::{QueryEvaluator, QueryResults};
/// use spargebra::SparqlParser;
///
/// let query = SparqlParser::new().parse_query("SELECT ?v WHERE {}")?;
/// let evaluator = QueryEvaluator::new();
/// let prepared_query = evaluator
///     .prepare(&query)
///     .substitute_variable(Variable::new("v")?, Literal::from(1));
///
/// if let QueryResults::Solutions(mut solutions) = prepared_query.execute(&Dataset::new())? {
///     assert_eq!(
///         solutions.next().unwrap()?.get("v"),
///         Some(&Literal::from(1).into())
///     );
/// }
/// # Result::<_, Box<dyn std::error::Error>>::Ok(())
/// ```
#[derive(Clone)]
#[must_use]
pub struct PreparedQuery<'a> {
    evaluator: &'a QueryEvaluator,
    query: &'a Query,
    dataset: QueryDatasetSpecification,
    substitutions: HashMap<Variable, Term>,
}

impl PreparedQuery<'_> {
    /// Substitute a variable with a given RDF term in the SPARQL query.
    ///
    /// The variable must be part of the `SELECT` clause to be substituted.
    ///
    /// Usage example:
    /// ```
    /// use oxrdf::{Dataset, Literal, Variable};
    /// use spareval::{QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let query = SparqlParser::new().parse_query("SELECT ?x ?v WHERE { BIND(?v+1 AS ?x) }")?;
    /// let evaluator = QueryEvaluator::new();
    /// let prepared_query = evaluator
    ///     .prepare(&query)
    ///     .substitute_variable(Variable::new("v")?, Literal::from(1));
    ///
    /// if let QueryResults::Solutions(mut solutions) = prepared_query.execute(&Dataset::new())? {
    ///     assert_eq!(
    ///         solutions.next().unwrap()?.get("x"),
    ///         Some(&Literal::from(2).into())
    ///     );
    /// }
    /// # Result::<_, Box<dyn std::error::Error>>::Ok(())
    /// ```
    #[inline]
    pub fn substitute_variable(
        mut self,
        variable: impl Into<Variable>,
        term: impl Into<Term>,
    ) -> Self {
        self.substitutions.insert(variable.into(), term.into());
        self
    }

    /// Returns [the query dataset specification](https://www.w3.org/TR/sparql11-query/#specifyingDataset) of this prepared query.
    #[inline]
    pub fn dataset(&self) -> &QueryDatasetSpecification {
        &self.dataset
    }
    /// Returns [the query dataset specification](https://www.w3.org/TR/sparql11-query/#specifyingDataset) of this prepared query.
    #[inline]
    pub fn dataset_mut(&mut self) -> &mut QueryDatasetSpecification {
        &mut self.dataset
    }

    /// Execute the SPARQL query against the given [`QueryableDataset`].
    pub fn execute<'b>(
        self,
        dataset: impl QueryableDataset<'b>,
    ) -> Result<QueryResults<'b>, QueryEvaluationError> {
        self.evaluate(dataset, false).0
    }

    /// Executes only a backend inference CONSTRUCT, retaining full-Term heads.
    /// Ordinary execute and QueryResults::Graph retain their strict RDF domain.
    pub fn execute_inference_construct<'b>(
        self,
        dataset: impl QueryableDataset<'b>,
    ) -> Result<QueryTripleIter<'b, oxrdf::GeneralizedTriple>, QueryEvaluationError> {
        self.evaluate_projected_inference_construct(
            dataset,
            construct_projection::InferenceConstruct,
            false,
        )
        .0
    }

    /// Explains the same inference-only head execution without losing body statistics.
    pub fn explain_inference_construct<'b>(
        self,
        dataset: impl QueryableDataset<'b>,
    ) -> (
        Result<QueryTripleIter<'b, oxrdf::GeneralizedTriple>, QueryEvaluationError>,
        QueryExplanation,
    ) {
        self.evaluate_projected_inference_construct(
            dataset,
            construct_projection::InferenceConstruct,
            true,
        )
    }

    /// Executes inference heads with an owner-specific, query-local internal projection.
    pub fn execute_projected_inference_construct<
        'b,
        D: QueryableDataset<'b>,
        P: InferenceProjection<'b, D>,
    >(
        self,
        dataset: D,
        projection: P,
    ) -> Result<QueryTripleIter<'b, P::Output>, QueryEvaluationError> {
        self.evaluate_projected_inference_construct(
            dataset,
            construct_projection::ProjectedInference(projection),
            false,
        )
        .0
    }

    fn evaluate_projected_inference_construct<
        'b,
        D: QueryableDataset<'b>,
        P: construct_projection::ConstructProjection<'b, D>,
    >(
        self,
        dataset: D,
        projection: P,
        explain: bool,
    ) -> (
        Result<QueryTripleIter<'b, P::Output>, QueryEvaluationError>,
        QueryExplanation,
    ) {
        let start_planning = PlanningClock::start(explain);
        let failure = |message| {
            (
                Err(QueryEvaluationError::Unexpected(Box::new(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    message,
                )))),
                QueryExplanation {
                    inner: Rc::new(EvalNodeWithStats::empty()),
                    with_stats: self.evaluator.run_stats,
                    planning_duration: start_planning.elapsed(),
                },
            )
        };
        let Query::Construct {
            template,
            pattern,
            base_iri,
            ..
        } = self.query
        else {
            return failure("Inference heads require a CONSTRUCT query");
        };
        if self
            .evaluator
            .prepared_algebra
            .as_ref()
            .is_some_and(|algebra| !algebra.matches(self.query))
        {
            return failure("Prepared RDFLib algebra does not match its query");
        }
        let pattern = self.evaluator.prepare_pattern(pattern, &self.substitutions);
        let planning_duration = start_planning.elapsed();
        let (results, inner) = match self.evaluator.simple_evaluator(
            dataset,
            self.dataset,
            base_iri,
            &self.substitutions,
            explain,
        ) {
            Ok(evaluator) => evaluator.evaluate_construct_projected(
                &pattern,
                template,
                self.substitutions,
                projection,
            ),
            Err(error) => (Err(error), Rc::new(EvalNodeWithStats::empty())),
        };
        (
            results,
            QueryExplanation {
                inner,
                with_stats: self.evaluator.run_stats,
                planning_duration,
            },
        )
    }

    pub fn explain<'b>(
        self,
        dataset: impl QueryableDataset<'b>,
    ) -> (
        Result<QueryResults<'b>, QueryEvaluationError>,
        QueryExplanation,
    ) {
        self.evaluate(dataset, true)
    }

    fn evaluate<'b>(
        self,
        dataset: impl QueryableDataset<'b>,
        explain: bool,
    ) -> (
        Result<QueryResults<'b>, QueryEvaluationError>,
        QueryExplanation,
    ) {
        let start_planning = PlanningClock::start(explain);
        if self
            .evaluator
            .prepared_algebra
            .as_ref()
            .is_some_and(|algebra| !algebra.matches(self.query))
        {
            return (
                Err(QueryEvaluationError::Unexpected(Box::new(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Prepared RDFLib algebra does not match its query",
                )))),
                QueryExplanation {
                    inner: Rc::new(EvalNodeWithStats::empty()),
                    with_stats: self.evaluator.run_stats,
                    planning_duration: start_planning.elapsed(),
                },
            );
        }
        let (results, plan_node_with_stats, planning_duration) = match self.query {
            Query::Select {
                pattern, base_iri, ..
            } => {
                let pattern = self.evaluator.prepare_pattern(pattern, &self.substitutions);
                let planning_duration = start_planning.elapsed();
                let (results, explanation) = match self.evaluator.simple_evaluator(
                    dataset,
                    self.dataset,
                    base_iri,
                    &self.substitutions,
                    explain,
                ) {
                    Ok(evaluator) => evaluator.evaluate_select(&pattern, self.substitutions),
                    Err(e) => (Err(e), Rc::new(EvalNodeWithStats::empty())),
                };
                (
                    results.map(QueryResults::Solutions),
                    explanation,
                    planning_duration,
                )
            }
            Query::Ask {
                pattern, base_iri, ..
            } => {
                let pattern = self.evaluator.prepare_pattern(pattern, &self.substitutions);
                let planning_duration = start_planning.elapsed();
                let (results, explanation) = match self.evaluator.simple_evaluator(
                    dataset,
                    self.dataset,
                    base_iri,
                    &self.substitutions,
                    explain,
                ) {
                    Ok(evaluator) => evaluator.evaluate_ask(&pattern, self.substitutions),
                    Err(e) => (Err(e), Rc::new(EvalNodeWithStats::empty())),
                };
                (
                    results.map(QueryResults::Boolean),
                    explanation,
                    planning_duration,
                )
            }
            Query::Construct {
                template,
                pattern,
                base_iri,
                ..
            } => {
                let pattern = self.evaluator.prepare_pattern(pattern, &self.substitutions);
                let planning_duration = start_planning.elapsed();
                let (results, explanation) = match self.evaluator.simple_evaluator(
                    dataset,
                    self.dataset,
                    base_iri,
                    &self.substitutions,
                    explain,
                ) {
                    Ok(evaluator) => {
                        evaluator.evaluate_construct(&pattern, template, self.substitutions)
                    }
                    Err(e) => (Err(e), Rc::new(EvalNodeWithStats::empty())),
                };
                (
                    results.map(QueryResults::Graph),
                    explanation,
                    planning_duration,
                )
            }
            Query::Describe {
                pattern, base_iri, ..
            } => {
                let pattern = self.evaluator.prepare_pattern(pattern, &self.substitutions);
                let planning_duration = start_planning.elapsed();
                let (results, explanation) = match self.evaluator.simple_evaluator(
                    dataset,
                    self.dataset,
                    base_iri,
                    &self.substitutions,
                    explain,
                ) {
                    Ok(evaluator) => evaluator.evaluate_describe(&pattern, self.substitutions),
                    Err(e) => (Err(e), Rc::new(EvalNodeWithStats::empty())),
                };
                (
                    results.map(QueryResults::Graph),
                    explanation,
                    planning_duration,
                )
            }
        };
        let explanation = QueryExplanation {
            inner: plan_node_with_stats,
            with_stats: self.evaluator.run_stats,
            planning_duration,
        };
        (results, explanation)
    }
}

/// A prepared SPARQL query.
///
/// Allows customizing things like the evaluation dataset and substituting variables.
///
/// Usage example:
/// ```
/// use oxrdf::{Dataset, GraphName, Literal, NamedNode, Quad};
/// use spareval::{DeleteInsertQuad, QueryEvaluator};
/// use spargebra::{GraphUpdateOperation, SparqlParser};
///
/// let ex = NamedNode::new("http://example.com")?;
/// let dataset = Dataset::from_iter([Quad::new(
///     ex.clone(),
///     ex.clone(),
///     Literal::from(0),
///     GraphName::DefaultGraph,
/// )]);
/// let update = SparqlParser::new().parse_update(
///     "DELETE { ?s ?p ?o } INSERT { ?s ?p ?o2 } WHERE { ?s ?p ?o BIND(?o +1 AS ?o2) }",
/// )?;
/// let GraphUpdateOperation::DeleteInsert {
///     delete,
///     insert,
///     pattern,
///     ..
/// } = &update.operations[0]
/// else {
///     unreachable!()
/// };
/// let results = QueryEvaluator::new()
///     .prepare_delete_insert(delete.clone(), insert.clone(), None, None, pattern)
///     .execute(&dataset)?
///     .collect::<Result<Vec<_>, _>>()?;
/// assert_eq!(
///     results,
///     vec![
///         DeleteInsertQuad::Delete(Quad::new(
///             ex.clone(),
///             ex.clone(),
///             Literal::from(0),
///             GraphName::DefaultGraph,
///         )),
///         DeleteInsertQuad::Insert(Quad::new(
///             ex.clone(),
///             ex.clone(),
///             Literal::from(1),
///             GraphName::DefaultGraph,
///         ))
///     ]
/// );
/// # Result::<_, Box<dyn std::error::Error>>::Ok(())
/// ```
#[derive(Clone)]
#[must_use]
pub struct PreparedDeleteInsertUpdate<'a> {
    evaluator: &'a QueryEvaluator,
    pattern: &'a spargebra::algebra::GraphPattern,
    delete: Vec<GroundQuadPattern>,
    insert: Vec<QuadPattern>,
    base_iri: Option<Iri<String>>,
    dataset: QueryDatasetSpecification,
}

impl PreparedDeleteInsertUpdate<'_> {
    /// Returns [the query dataset specification](https://www.w3.org/TR/sparql11-query/#specifyingDataset) of this prepared update.
    #[inline]
    pub fn dataset(&self) -> &QueryDatasetSpecification {
        &self.dataset
    }
    /// Returns [the query dataset specification](https://www.w3.org/TR/sparql11-query/#specifyingDataset) of this prepared update.
    #[inline]
    pub fn dataset_mut(&mut self) -> &mut QueryDatasetSpecification {
        &mut self.dataset
    }

    /// Execute the SPARQL query against the given [`QueryableDataset`].
    pub fn execute<'b>(
        self,
        dataset: impl QueryableDataset<'b>,
    ) -> Result<DeleteInsertIter<'b>, QueryEvaluationError> {
        if self.evaluator.prepared_algebra.is_some() {
            return Err(QueryEvaluationError::Unexpected(Box::new(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Prepared RDFLib query algebra cannot configure an UPDATE",
            ))));
        }
        let mut pattern = self
            .evaluator
            .prepare_pattern(self.pattern, &HashMap::new());
        if let Some(bindings) = &self.evaluator.initial_bindings {
            // bounded: variables in the update algebra and supplied parameters.
            // Templates may reference globals absent from WHERE, whereas SELECT
            // must hide those same variables from its public result projection.
            let mut variables = bindings.keys().cloned().collect::<Vec<_>>();
            pattern.lookup_used_variables(&mut |variable| {
                if !variables.contains(variable) {
                    variables.push(variable.clone());
                }
            });
            pattern = Arc::new(GraphPattern::project(
                Arc::unwrap_or_clone(pattern),
                variables,
            ));
        }
        let (solutions, _) = self
            .evaluator
            .simple_evaluator(
                dataset,
                self.dataset,
                &self.base_iri,
                &HashMap::new(),
                false,
            )?
            .for_update()
            .evaluate_select(&pattern, []);
        Ok(DeleteInsertIter::new(
            solutions?,
            self.delete,
            self.insert,
            self.evaluator.initial_bindings.clone(),
        ))
    }
}

pub(crate) type CustomAggregateFunctionRegistry = HashMap<
    NamedNode,
    Arc<dyn (Fn() -> Box<dyn AggregateFunctionAccumulator + Send + Sync>) + Send + Sync>,
>;

/// A trait for custom aggregate function implementation.
///
/// The accumulator accumulates values using the [`accumulate`](Self::accumulate) method
/// and returns a final aggregated value (or an error) using [`finish`](Self::finish).
///
/// See [`QueryEvaluator::with_custom_aggregate_function`] for an example.
pub trait AggregateFunctionAccumulator {
    fn accumulate(&mut self, element: Term);
    fn finish(&mut self) -> Option<Term>;
}

/// An extended SPARQL query [dataset specification](https://www.w3.org/TR/sparql11-query/#specifyingDataset).
///
/// Allows setting blank node graph names and that the default graph is the union of all named graphs.
#[derive(Eq, PartialEq, Debug, Clone, Hash)]
pub struct QueryDatasetSpecification {
    default: Option<Vec<GraphName>>,
    named: Option<Vec<NamedOrBlankNode>>,
}

impl QueryDatasetSpecification {
    pub fn new() -> Self {
        Self {
            default: Some(vec![GraphName::DefaultGraph]),
            named: None,
        }
    }

    /// Checks if this dataset specification is the default one
    /// (i.e., the default graph is the store default graph, and all named graphs included in the queried store are available)
    pub fn is_default_dataset(&self) -> bool {
        // TODO: rename to is_default?
        self.default
            .as_ref()
            .is_some_and(|t| t == &[GraphName::DefaultGraph])
            && self.named.is_none()
    }

    /// Returns the list of the store graphs that are available to the query as the default graph or `None` if the union of all graphs is used as the default graph.
    /// This list is by default only the store default graph.
    pub fn default_graph_graphs(&self) -> Option<&[GraphName]> {
        self.default.as_deref()
    }

    /// Sets the default graph of the query to be the union of all the graphs in the queried store.
    ///
    /// ```
    /// use oxrdf::{Dataset, NamedNode, Quad};
    /// use spareval::{QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let dataset = Dataset::from_iter([Quad::new(
    ///     NamedNode::new("http://example.com/s")?,
    ///     NamedNode::new("http://example.com/p")?,
    ///     NamedNode::new("http://example.com/o")?,
    ///     NamedNode::new("http://example.com/g")?,
    /// )]);
    /// let query = SparqlParser::new().parse_query("SELECT * WHERE { ?s ?p ?o }")?;
    /// let evaluator = QueryEvaluator::new();
    /// let mut prepared = evaluator.prepare(&query);
    /// prepared
    ///     .dataset_mut()
    ///     .set_default_graph(vec![NamedNode::new("http://example.com/g")?.into()]);
    /// if let QueryResults::Solutions(mut solutions) = prepared.execute(&dataset)? {
    ///     assert_eq!(
    ///         solutions.next().unwrap()?.get("s"),
    ///         Some(&NamedNode::new("http://example.com/s")?.into())
    ///     );
    /// }
    ///
    /// # Ok::<_, Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_default_graph_as_union(&mut self) {
        self.default = None;
    }

    /// Sets the list of graphs the query should consider as being part of the default graph.
    ///
    /// By default, only the store default graph is considered.
    /// ```
    /// use oxrdf::{Dataset, NamedNode, Quad};
    /// use spareval::{QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let dataset = Dataset::from_iter([Quad::new(
    ///     NamedNode::new("http://example.com/s")?,
    ///     NamedNode::new("http://example.com/p")?,
    ///     NamedNode::new("http://example.com/o")?,
    ///     NamedNode::new("http://example.com/g")?,
    /// )]);
    /// let query = SparqlParser::new().parse_query("SELECT * WHERE { ?s ?p ?o }")?;
    /// let evaluator = QueryEvaluator::new();
    /// let mut prepared = evaluator.prepare(&query);
    /// prepared
    ///     .dataset_mut()
    ///     .set_default_graph(vec![NamedNode::new("http://example.com/g")?.into()]);
    /// if let QueryResults::Solutions(mut solutions) = prepared.execute(&dataset)? {
    ///     assert_eq!(
    ///         solutions.next().unwrap()?.get("s"),
    ///         Some(&NamedNode::new("http://example.com/s")?.into())
    ///     );
    /// }
    ///
    /// # Ok::<_, Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_default_graph(&mut self, graphs: Vec<GraphName>) {
        self.default = Some(graphs)
    }

    /// Returns the list of the available named graphs for the query or `None` if all graphs are available
    pub fn available_named_graphs(&self) -> Option<&[NamedOrBlankNode]> {
        self.named.as_deref()
    }

    /// Sets the list of allowed named graphs in the query.
    ///
    /// ```
    /// use oxrdf::{Dataset, NamedNode, Quad};
    /// use spareval::{QueryEvaluator, QueryResults};
    /// use spargebra::SparqlParser;
    ///
    /// let dataset = Dataset::from_iter([Quad::new(
    ///     NamedNode::new("http://example.com/s")?,
    ///     NamedNode::new("http://example.com/p")?,
    ///     NamedNode::new("http://example.com/o")?,
    ///     NamedNode::new("http://example.com/g")?,
    /// )]);
    /// let query = SparqlParser::new().parse_query("SELECT * WHERE { ?s ?p ?o }")?;
    /// let evaluator = QueryEvaluator::new();
    /// let mut prepared = evaluator.prepare(&query);
    /// prepared
    ///     .dataset_mut()
    ///     .set_available_named_graphs(Vec::new());
    /// if let QueryResults::Solutions(mut solutions) = prepared.execute(&dataset)? {
    ///     assert!(solutions.next().is_none(),);
    /// }
    ///
    /// # Ok::<_, Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_available_named_graphs(&mut self, named_graphs: Vec<NamedOrBlankNode>) {
        self.named = Some(named_graphs);
    }
}

impl Default for QueryDatasetSpecification {
    fn default() -> Self {
        Self::new()
    }
}

impl From<QueryDataset> for QueryDatasetSpecification {
    fn from(dataset: QueryDataset) -> Self {
        Self {
            default: Some(dataset.default.into_iter().map(Into::into).collect()),
            named: dataset
                .named
                .map(|named| named.into_iter().map(Into::into).collect()),
        }
    }
}

/// The explanation of a query.
#[derive(Clone)]
pub struct QueryExplanation {
    inner: Rc<EvalNodeWithStats>,
    with_stats: bool,
    planning_duration: Option<DayTimeDuration>,
}

impl QueryExplanation {
    /// Writes the explanation as JSON.
    pub fn write_in_json(&self, writer: impl io::Write) -> io::Result<()> {
        let mut serializer = WriterJsonSerializer::new(writer);
        serializer.serialize_event(JsonEvent::StartObject)?;
        if let Some(planning_duration) = self.planning_duration {
            serializer
                .serialize_event(JsonEvent::ObjectKey("planning duration in seconds".into()))?;
            serializer.serialize_event(JsonEvent::Number(
                planning_duration.as_seconds().to_string().into(),
            ))?;
        }
        serializer.serialize_event(JsonEvent::ObjectKey("plan".into()))?;
        self.inner.json_node(&mut serializer, self.with_stats)?;
        serializer.serialize_event(JsonEvent::EndObject)
    }
}

impl fmt::Debug for QueryExplanation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut obj = f.debug_struct("QueryExplanation");
        if let Some(planning_duration) = self.planning_duration {
            obj.field(
                "planning duration in seconds",
                &f32::from(Float::from(planning_duration.as_seconds())),
            );
        }
        obj.field("tree", &self.inner);
        obj.finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxrdf::vocab::xsd;
    use oxrdf::{Dataset, Literal, Term};
    use spargebra::SparqlParser;
    use sparopt::algebra::{Expression, GraphPattern};

    #[test]
    fn only_an_explanation_reads_the_planning_clock() {
        let data = Dataset::new();
        let query = SparqlParser::new().parse_query("ASK { ?s ?p ?o }").unwrap();
        let evaluator = QueryEvaluator::new();
        let (result, plain) = evaluator.prepare(&query).evaluate(&data, false);
        assert!(matches!(result, Ok(QueryResults::Boolean(false))));
        assert!(plain.planning_duration.is_none());
        let (result, explained) = evaluator.prepare(&query).explain(&data);
        assert!(matches!(result, Ok(QueryResults::Boolean(false))));
        assert!(explained.planning_duration.is_some());
    }

    #[test]
    fn now_is_one_instant_across_every_solution_of_an_evaluation() {
        let data = Dataset::new();
        let query = SparqlParser::new()
            .parse_query(
                "SELECT ?x ?n ?m { VALUES ?x { 1 2 3 } BIND(NOW() AS ?n) \
                 { SELECT (NOW() AS ?m) {} } }",
            )
            .unwrap();
        let Ok(QueryResults::Solutions(rows)) =
            QueryEvaluator::new().prepare(&query).execute(&data)
        else {
            panic!("SELECT yields solutions");
        };
        let mut instants = std::collections::BTreeSet::new();
        let mut count = 0;
        for row in rows {
            let row = row.unwrap();
            instants.insert(row.get("n").unwrap().to_string());
            instants.insert(row.get("m").unwrap().to_string());
            count += 1;
        }
        assert_eq!(count, 3);
        assert_eq!(instants.len(), 1);
    }

    // As in RDFLib. SPARQL 1.1 (17.4.2.9) wants the same node only within one solution, and
    // another one for the same text in another solution.
    #[test]
    fn bnode_of_a_text_is_one_new_node_across_every_solution_of_an_evaluation() {
        let data = Dataset::new();
        let query = SparqlParser::new()
            .parse_query(
                "SELECT ?n ?m { VALUES ?x { 1 2 3 } BIND(BNODE(\"b1\") AS ?n) \
                 { SELECT (BNODE(\"b1\") AS ?m) {} } \
                 FILTER EXISTS { BIND(BNODE(\"b1\") AS ?o) FILTER(?o = ?n) } }",
            )
            .unwrap();
        let nodes = || {
            let Ok(QueryResults::Solutions(rows)) =
                QueryEvaluator::new().prepare(&query).execute(&data)
            else {
                panic!("SELECT yields solutions");
            };
            let mut nodes = std::collections::BTreeSet::new();
            let mut count = 0;
            for row in rows {
                let row = row.unwrap();
                nodes.insert(row.get("n").unwrap().to_string());
                nodes.insert(row.get("m").unwrap().to_string());
                count += 1;
            }
            assert_eq!((count, nodes.len()), (3, 1));
            nodes.pop_first().unwrap()
        };
        let (first, second) = (nodes(), nodes());
        assert_ne!(first, second);
        assert_ne!(first, "_:b1");
    }

    #[test]
    fn update_templates_use_initial_context_with_local_bind_overrides() {
        let data = Dataset::new();
        let literal = Literal::new_typed_literal("01", xsd::INTEGER);
        let evaluator = QueryEvaluator::new().with_initial_bindings([
            (
                Variable::new("s").unwrap(),
                NamedNode::new("urn:a").unwrap().into(),
            ),
            (Variable::new("v").unwrap(), literal.clone().into()),
        ]);
        for (source, subject) in [
            ("INSERT {?s <urn:p> ?v} WHERE {}", "urn:a"),
            (
                "INSERT {?s <urn:p> ?v} WHERE {BIND(<urn:b> AS ?s)}",
                "urn:b",
            ),
            (
                "INSERT {?s <urn:p> ?v} WHERE {{SELECT ?v WHERE {BIND(\"01\"^^<http://www.w3.org/2001/XMLSchema#integer> AS ?v)}}}",
                "urn:a",
            ),
            ("INSERT {?s <urn:p> ?v} WHERE {}", "urn:a"),
        ] {
            let update = SparqlParser::new()
                .with_rdflib_query_context()
                .parse_update(source)
                .unwrap();
            let spargebra::GraphUpdateOperation::DeleteInsert {
                delete,
                insert,
                pattern,
                ..
            } = &update.operations[0]
            else {
                panic!("delete/insert")
            };
            let mutations = evaluator
                .prepare_delete_insert(delete.clone(), insert.clone(), None, None, pattern)
                .execute(&data)
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(
                mutations,
                vec![DeleteInsertQuad::Insert(oxrdf::Quad::new(
                    NamedNode::new(subject).unwrap(),
                    NamedNode::new("urn:p").unwrap(),
                    literal.clone(),
                    GraphName::DefaultGraph,
                ))]
            );
        }
    }

    #[cfg(feature = "cached-query-plans")]
    #[test]
    fn cached_plans_keep_base_iris_and_generated_blank_nodes_per_execution() {
        let evaluator = QueryEvaluator::new();
        let data = Dataset::new();
        let mut previous_node = None;
        for base in ["https://first.example/", "https://second.example/"] {
            let query = SparqlParser::new()
                .with_base_iri(base)
                .unwrap()
                .parse_query("SELECT (IRI(\"relative\") AS ?iri) (BNODE() AS ?node) WHERE {}")
                .unwrap();
            let QueryResults::Solutions(mut rows) =
                evaluator.prepare(&query).execute(&data).unwrap()
            else {
                panic!("expected solutions")
            };
            let row = rows.next().unwrap().unwrap();
            assert_eq!(
                row.get("iri"),
                Some(&NamedNode::new(format!("{base}relative")).unwrap().into())
            );
            let node = row.get("node").unwrap().clone();
            assert!(matches!(node, Term::BlankNode(_)));
            assert_ne!(Some(&node), previous_node.as_ref());
            previous_node = Some(node);
        }
    }

    #[cfg(feature = "cached-query-plans")]
    #[test]
    fn cached_plans_keep_binding_values_and_function_callbacks_per_execution() {
        let query = SparqlParser::new()
            .parse_query("SELECT ?this (<urn:current>() AS ?value) WHERE { FILTER(BOUND(?this)) }")
            .unwrap();
        let data = Dataset::new();
        for value in [1, 2, 3] {
            let evaluator = QueryEvaluator::new()
                .with_custom_function(NamedNode::new("urn:current").unwrap(), move |_| {
                    Some(Literal::from(value).into())
                });
            let this = Term::BlankNode(oxrdf::BlankNode::new(format!("node{value}")).unwrap());
            let QueryResults::Solutions(mut rows) = evaluator
                .prepare(&query)
                .substitute_variable(Variable::new("this").unwrap(), this.clone())
                .execute(&data)
                .unwrap()
            else {
                panic!("expected solutions")
            };
            let row = rows.next().unwrap().unwrap();
            assert_eq!(row.get("this"), Some(&this));
            assert_eq!(row.get("value"), Some(&Literal::from(value).into()));
            assert!(rows.next().is_none());
            let QueryResults::Solutions(mut unbound) =
                evaluator.prepare(&query).execute(&data).unwrap()
            else {
                panic!("expected solutions")
            };
            assert!(unbound.next().is_none());
        }
    }

    #[cfg(feature = "cached-query-plans")]
    #[test]
    fn cached_plans_read_current_data_for_all_query_forms() {
        for text in [
            "SELECT ?s WHERE { ?s <urn:p> ?o }",
            "ASK { ?s <urn:p> ?o }",
            "CONSTRUCT { ?s <urn:q> ?o } WHERE { ?s <urn:p> ?o }",
            "DESCRIBE ?s WHERE { ?s <urn:p> ?o }",
        ] {
            let query = SparqlParser::new().parse_query(text).unwrap();
            let evaluator = QueryEvaluator::new();
            let mut data = Dataset::new();
            for populated in [false, true, false] {
                if populated {
                    data.insert(
                        oxrdf::Quad::new(
                            NamedNode::new("urn:s").unwrap(),
                            NamedNode::new("urn:p").unwrap(),
                            Literal::from(1),
                            GraphName::DefaultGraph,
                        )
                        .as_ref(),
                    );
                } else {
                    data.clear();
                }
                for evaluator in [&evaluator, &evaluator.clone().without_optimizations()] {
                    match evaluator.prepare(&query).execute(&data).unwrap() {
                        QueryResults::Boolean(value) => assert_eq!(value, populated),
                        QueryResults::Solutions(rows) => {
                            assert_eq!(rows.count(), usize::from(populated))
                        }
                        QueryResults::Graph(rows) => {
                            assert_eq!(rows.count(), usize::from(populated))
                        }
                    }
                }
            }
        }
    }

    fn check_custom_function_term_policy(exact: bool) {
        let name = NamedNode::new("urn:test:identity").unwrap();
        for input in [
            Literal::new_typed_literal("01", xsd::INTEGER),
            Literal::new_typed_literal("value", xsd::STRING),
        ] {
            let input = Term::Literal(input);
            let expected = if exact {
                input.clone()
            } else {
                ExpressionTerm::from(input.clone()).into()
            };
            let expected_arg = expected.clone();
            let evaluator = QueryEvaluator::new().with_custom_function(name.clone(), move |args| {
                assert_eq!(args, &[expected_arg.clone()]);
                Some(args[0].clone())
            });
            let data = Dataset::from_iter([oxrdf::Quad::new(
                NamedNode::new("urn:s").unwrap(),
                NamedNode::new("urn:p").unwrap(),
                input,
                GraphName::DefaultGraph,
            )]);
            let query = SparqlParser::new().parse_query(
                "SELECT (<urn:test:identity>(?value) AS ?result) WHERE { <urn:s> <urn:p> ?value }"
            ).unwrap();
            let QueryResults::Solutions(mut rows) =
                evaluator.prepare(&query).execute(&data).unwrap()
            else {
                panic!("expected SELECT results");
            };
            assert_eq!(rows.next().unwrap().unwrap().get("result"), Some(&expected));
            assert!(rows.next().is_none());
        }
    }

    #[test]
    #[cfg(feature = "exact-custom-function-terms")]
    fn custom_function_exact_terms_opt_in() {
        check_custom_function_term_policy(true);
    }

    #[test]
    #[cfg(not(feature = "exact-custom-function-terms"))]
    fn custom_function_upstream_terms_default() {
        check_custom_function_term_policy(false);
    }

    #[test]
    fn evaluate_expression_literal_and_arithmetic() {
        let evaluator = QueryEvaluator::new();

        // Simple literal
        let expr = Expression::from(Literal::from(3_i32));
        let term = evaluator.evaluate_expression(&expr, std::iter::empty());
        assert_eq!(term, Some(Term::from(Literal::from(3_i32))));

        // 1 + 2 = 3
        let add = Expression::Add(
            Box::new(Expression::from(Literal::from(1_i32))),
            Box::new(Expression::from(Literal::from(2_i32))),
        );
        let term = evaluator.evaluate_expression(&add, std::iter::empty());
        assert_eq!(term, Some(Term::from(Literal::from(3_i32))));
    }

    #[test]
    fn evaluate_expression_with_variable_substitution() {
        let evaluator = QueryEvaluator::new();
        let x = Variable::new("x").unwrap();

        // ?x + 2 with ?x = 1 => 3
        let expr = Expression::Add(
            Box::new(Expression::from(x.clone())),
            Box::new(Expression::from(Literal::from(2_i32))),
        );
        let one: Term = Literal::from(1_i32).into();
        let result = evaluator.evaluate_expression(&expr, [(&x, one)]);
        assert_eq!(result, Some(Term::from(Literal::from(3_i32))));
    }

    #[test]
    fn evaluate_expression_with_unbound_variable_returns_none() {
        let evaluator = QueryEvaluator::new();
        let x = Variable::new("x").unwrap();
        let expr = Expression::from(x);
        let result = evaluator.evaluate_expression(&expr, std::iter::empty());
        assert!(result.is_none());
    }

    #[test]
    fn evaluate_effective_boolean_value_expression_basic() {
        let evaluator = QueryEvaluator::new();

        // Numeric EBV: 0 -> false, non-zero -> true
        let zero = Expression::from(Literal::from(0_i32));
        let five = Expression::from(Literal::from(5_i32));
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&zero, std::iter::empty()),
            Some(false)
        );
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&five, std::iter::empty()),
            Some(true)
        );

        // String EBV: empty -> false, non-empty -> true
        let empty_str = Expression::from(Literal::from(""));
        let non_empty_str = Expression::from(Literal::from("a"));
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&empty_str, std::iter::empty()),
            Some(false)
        );
        assert_eq!(
            evaluator
                .evaluate_effective_boolean_value_expression(&non_empty_str, std::iter::empty()),
            Some(true)
        );
    }

    #[test]
    fn evaluate_effective_boolean_value_expression_exists() {
        let evaluator = QueryEvaluator::new();

        // EXISTS {} (empty) -> false
        let exists_empty = Expression::exists(GraphPattern::empty());
        assert_eq!(
            evaluator
                .evaluate_effective_boolean_value_expression(&exists_empty, std::iter::empty()),
            Some(false)
        );

        // EXISTS { VALUES () {} } (empty singleton) -> true
        let exists_unit = Expression::exists(GraphPattern::empty_singleton());
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&exists_unit, std::iter::empty()),
            Some(true)
        );
    }

    #[test]
    fn evaluate_effective_boolean_value_expression_non_boolean_term() {
        let evaluator = QueryEvaluator::new();

        // NamedNode has no EBV
        let iri = NamedNode::new("http://example.com/").unwrap();
        let nn = Expression::from(iri);
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&nn, std::iter::empty()),
            None
        );

        // dateTime literal has no EBV
        let dt = Literal::new_typed_literal("2020-01-01T00:00:00Z", xsd::DATE_TIME);
        let expr = Expression::from(dt);
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&expr, std::iter::empty()),
            None
        );
    }

    #[test]
    fn evaluate_effective_boolean_value_expression_boolean_lexical_forms() {
        let evaluator = QueryEvaluator::new();
        let one = Expression::from(Literal::new_typed_literal("1", xsd::BOOLEAN));
        let zero = Expression::from(Literal::new_typed_literal("0", xsd::BOOLEAN));
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&one, std::iter::empty()),
            Some(true)
        );
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&zero, std::iter::empty()),
            Some(false)
        );
    }

    #[test]
    fn evaluate_effective_boolean_value_expression_logic_with_errors() {
        let evaluator = QueryEvaluator::new();

        // OR(error, false) => error (None)
        let errorish = Expression::from(NamedNode::new("http://e/iri").unwrap());
        let or_expr = Expression::or_all([errorish, Expression::from(Literal::from(false))]);
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&or_expr, std::iter::empty()),
            None
        );

        // AND(false, error) => false
        let errorish = Expression::from(NamedNode::new("http://e/iri2").unwrap());
        let and_expr = Expression::and_all([Expression::from(Literal::from(false)), errorish]);
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&and_expr, std::iter::empty()),
            Some(false)
        );

        // AND(true, error) => error (None)
        let errorish = Expression::from(NamedNode::new("http://e/iri3").unwrap());
        let and_expr = Expression::and_all([Expression::from(Literal::from(true)), errorish]);
        assert_eq!(
            evaluator.evaluate_effective_boolean_value_expression(&and_expr, std::iter::empty()),
            None
        );
    }

    #[test]
    fn evaluate_expression_equality_returns_boolean_literal() {
        let evaluator = QueryEvaluator::new();
        let eq = Expression::equal(
            Expression::from(Literal::from(1_i32)),
            Expression::from(Literal::from(1_i32)),
        );
        let term = evaluator.evaluate_expression(&eq, std::iter::empty());
        assert_eq!(term, Some(Term::from(Literal::from(true))));
    }

    #[test]
    fn evaluate_expression_arithmetic_with_unbound_variable_is_none() {
        let evaluator = QueryEvaluator::new();
        let x = Variable::new("x").unwrap();
        let expr = Expression::Add(
            Box::new(Expression::from(Literal::from(2_i32))),
            Box::new(Expression::from(x)),
        );
        let result = evaluator.evaluate_expression(&expr, std::iter::empty());
        assert!(result.is_none());
    }

    #[cfg(not(target_family = "wasm"))] // Requires threads to set the stack size.
    #[test]
    fn execute_does_not_format_long_expressions() {
        // Overflows the stack if execute() builds the labels.
        let query = SparqlParser::new()
            .parse_query(&format!(
                "SELECT * WHERE {{ ?s ?p ?o FILTER(?o IN ({})) }}",
                (0..50_000)
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .unwrap();
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let dataset = Dataset::new();
                let results = QueryEvaluator::new()
                    .prepare(&query)
                    .execute(&dataset)
                    .unwrap();
                if let QueryResults::Solutions(solutions) = results {
                    assert_eq!(solutions.count(), 0);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn explain_formats_expressions() {
        let query = SparqlParser::new()
            .parse_query("SELECT * WHERE { ?s ?p ?o FILTER(?o IN (1, 2)) }")
            .unwrap();
        let (_, explanation) = QueryEvaluator::new()
            .prepare(&query)
            .explain(&Dataset::new());
        assert!(format!("{explanation:?}").contains("Filter("));
    }
}

#[cfg(test)]
mod source_identity_tests {
    #[test]
    fn compiled_evaluator_identity_is_a_compact_build_digest() {
        let digest = super::implementation_fingerprint();
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}
