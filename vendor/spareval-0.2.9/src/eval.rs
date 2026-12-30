use crate::big_number::{
    Operation, calculate, calculate_overflow, cmp_exact_and_double, exact_decimal, exact_value,
};
use crate::construct_cache::ConstructCache;
use crate::construct_projection::{ConstructProjection, StrictConstruct};
#[cfg(feature = "sparql-12")]
use crate::dataset::ExpressionTriple;
use crate::dataset::{ExpressionTerm, InternalQuad, QueryableDataset};
use crate::error::QueryEvaluationError;
#[cfg(feature = "exact-custom-function-terms")]
use crate::expression::try_build_string_cast;
use crate::expression::{
    CustomFunctionRegistry, ExpressionEvaluator, ExpressionEvaluatorContext, NumericBinaryOperands,
    build_expression_evaluator, can_return_exact_term, try_build_internal_expression_evaluator,
};
use crate::model::{QuerySolutionIter, QueryTripleIter};
use crate::outer_row::{OuterRow, OuterValues};
use crate::service::ServiceHandlerRegistry;
use crate::term_constructors;
use crate::used_names::UsedNames;
use crate::{
    AggregateFunctionAccumulator, CustomAggregateFunctionRegistry, QueryDatasetSpecification,
};
use bigdecimal::BigDecimal;
use json_event_parser::{JsonEvent, WriterJsonSerializer};
use oxiri::Iri;
use oxrdf::vocab::xsd;
#[cfg(feature = "sparql-12")]
use oxrdf::{BaseDirection, NamedOrBlankNode};
use oxrdf::{
    BlankNode, GraphName, Language, Literal, NamedNode, NamedNodeRef, Term, TermRef, Triple,
    Variable,
};
use oxsdatatypes::{DateTime, DayTimeDuration, Decimal, Double, Float, Integer};
#[cfg(feature = "sep-0002")]
use oxsdatatypes::{Duration, YearMonthDuration};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet, FxHasher};
use spargebra::algebra::{AggregateFunction, PropertyPathExpression};
#[cfg(feature = "sparql-12")]
use spargebra::term::GroundTriple;
use spargebra::term::{
    GroundTerm, GroundTermPattern, NamedNodePattern, TermPattern, TriplePattern,
};
use sparopt::algebra::{
    AggregateExpression, Expression, GraphPattern, JoinAlgorithm, LazyJoin, LeftJoinAlgorithm,
    MinusAlgorithm, OrderExpression,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{Hash, Hasher};
use std::iter::{Peekable, empty, once};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, atomic};
use std::{fmt, io};
#[path = "group_alone.rs"]
mod group_alone;
use group_alone::{Wanted, WantedCell, WantedOptional, WantedValues};
#[path = "inference_template.rs"]
mod inference_template;
use inference_template::internal as get_internal_inference_template_value;
#[path = "per_graph.rs"]
mod per_graph;
use per_graph::{ActiveGraph, ActiveGraphs};

// TODO: make expression raise error when relevant (storage I/O)

type InternalTupleEvaluator<'a, T> =
    Rc<dyn Fn(InternalTuple<T>) -> InternalTuplesIterator<'a, T> + 'a>;

/// Wrapper on top of [`QueryableDataset`]
pub(crate) struct EvalDataset<'a, D: QueryableDataset<'a>> {
    pub(crate) dataset: Rc<D>,
    specification: EncodedDatasetSpec<D::InternalTerm>,
    cancellation_token: CancellationToken,
    _lifetime: PhantomData<&'a ()>,
}

impl<'a, D: QueryableDataset<'a>> EvalDataset<'a, D> {
    fn new(
        dataset: D,
        specification: QueryDatasetSpecification,
        cancellation_token: CancellationToken,
    ) -> Result<Self, QueryEvaluationError> {
        let specification = EncodedDatasetSpec {
            default: specification
                .default
                .map(|graph_names| {
                    graph_names
                        .into_iter()
                        .map(|graph_name| {
                            Ok(match graph_name {
                                GraphName::NamedNode(n) => {
                                    Some(dataset.internalize_term(n.into())?)
                                }
                                GraphName::BlankNode(n) => {
                                    Some(dataset.internalize_term(n.into())?)
                                }
                                GraphName::DefaultGraph => None,
                            })
                        })
                        .collect()
                })
                .transpose()
                .map_err(|e: D::Error| QueryEvaluationError::Dataset(Box::new(e)))?,
            named: specification
                .named
                .map(|graph_names| {
                    graph_names
                        .into_iter()
                        .map(|graph_name| dataset.internalize_term(graph_name.into()))
                        .collect::<Result<Vec<_>, _>>()
                        .map(|mut names: Vec<D::InternalTerm>| {
                            // Naming a graph twice does not add a second graph.
                            let mut seen = FxHashSet::default();
                            names.retain(|name| seen.insert(name.clone()));
                            names
                        })
                })
                .transpose()
                .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))?,
        };
        Ok(Self {
            dataset: Rc::new(dataset),
            specification,
            cancellation_token,
            _lifetime: PhantomData,
        })
    }

    fn underlying_internal_quads_for_pattern(
        &self,
        subject: Option<&D::InternalTerm>,
        predicate: Option<&D::InternalTerm>,
        object: Option<&D::InternalTerm>,
        graph_name: Option<Option<&D::InternalTerm>>,
    ) -> impl Iterator<Item = Result<InternalQuad<D::InternalTerm>, QueryEvaluationError>> + use<'a, D>
    {
        let cancellation_token = self.cancellation_token.clone();
        self.dataset
            .internal_quads_for_pattern(subject, predicate, object, graph_name)
            .map(move |r| {
                cancellation_token.ensure_alive()?;
                r.map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
            })
    }

    fn internal_quads_for_pattern(
        &self,
        subject: Option<&D::InternalTerm>,
        predicate: Option<&D::InternalTerm>,
        object: Option<&D::InternalTerm>,
        graph_name: Option<Option<&D::InternalTerm>>,
    ) -> Box<dyn Iterator<Item = Result<InternalQuad<D::InternalTerm>, QueryEvaluationError>> + 'a>
    {
        if let Some(graph_name) = graph_name {
            // A graph (named or default), has been specified, we only query it
            if let Some(graph_name) = graph_name {
                // We query a specific named graph of data (possibly including the global default graph)
                if self
                    .specification
                    .named
                    .as_ref()
                    .is_none_or(|d| d.contains(graph_name))
                {
                    // It is in the set of allowed named graphs (if this set exists), we query it
                    Box::new(self.underlying_internal_quads_for_pattern(
                        subject,
                        predicate,
                        object,
                        Some(Some(graph_name)),
                    ))
                } else {
                    Box::new(empty())
                }
            } else if let Some(default_graph_graphs) = &self.specification.default {
                // The default graph is queried, and it is set to something and not the union of all graphs
                if default_graph_graphs.len() == 1 {
                    // There is a single graph in the default graph, we return it directly
                    Box::new(
                        self.underlying_internal_quads_for_pattern(
                            subject,
                            predicate,
                            object,
                            Some(default_graph_graphs[0].as_ref()),
                        )
                        .map(|quad| {
                            let mut quad = quad?;
                            quad.graph_name = None;
                            Ok(quad)
                        }),
                    )
                } else {
                    #[cfg(feature = "rdf-set-union")]
                    let mut seen = FxHashSet::default();
                    let iters = default_graph_graphs
                        .iter()
                        .map(|graph_name| {
                            self.underlying_internal_quads_for_pattern(
                                subject,
                                predicate,
                                object,
                                Some(graph_name.as_ref()),
                            )
                        })
                        .collect::<Vec<_>>();
                    Box::new(
                        iters
                            .into_iter()
                            .flatten()
                            .filter(move |quad| {
                                #[cfg(feature = "rdf-set-union")]
                                {
                                    match quad {
                                        Err(_) => true,
                                        Ok(quad) => seen.insert((
                                            quad.subject.clone(),
                                            quad.predicate.clone(),
                                            quad.object.clone(),
                                        )),
                                    }
                                }
                                #[cfg(not(feature = "rdf-set-union"))]
                                {
                                    let _ = quad;
                                    true
                                }
                            })
                            .map(|quad| {
                                let mut quad = quad?;
                                quad.graph_name = None;
                                Ok(quad)
                            }),
                    )
                }
            } else {
                // The default graph has not been set, it is the union of all graphs, we query all graphs
                #[cfg(feature = "rdf-set-union")]
                if let Some(unique) = self
                    .dataset
                    .internal_unique_default_union_quads_for_pattern(
                        subject,
                        predicate,
                        object,
                        &self.cancellation_token,
                    )
                {
                    return unique;
                }
                #[cfg(feature = "rdf-set-union")]
                let mut seen = FxHashSet::default();
                Box::new(
                    self.underlying_internal_quads_for_pattern(subject, predicate, object, None)
                        .filter(move |quad| {
                            #[cfg(feature = "rdf-set-union")]
                            {
                                match quad {
                                    Err(_) => true,
                                    Ok(quad) => seen.insert((
                                        quad.subject.clone(),
                                        quad.predicate.clone(),
                                        quad.object.clone(),
                                    )),
                                }
                            }
                            #[cfg(not(feature = "rdf-set-union"))]
                            {
                                let _ = quad;
                                true
                            }
                        })
                        .map(|quad| {
                            let mut quad = quad?;
                            quad.graph_name = None;
                            Ok(quad)
                        }),
                )
            }
        } else if let Some(named_graphs) = &self.specification.named {
            // The list of possible named graphs has been set, we only query these named graphs
            let iters = named_graphs
                .iter()
                .map(|graph_name| {
                    self.underlying_internal_quads_for_pattern(
                        subject,
                        predicate,
                        object,
                        Some(Some(graph_name)),
                    )
                })
                .collect::<Vec<_>>();
            Box::new(iters.into_iter().flatten())
        } else {
            // We query all named graphs because the list of named graphs has not been set
            Box::new(
                self.underlying_internal_quads_for_pattern(subject, predicate, object, None)
                    .filter(|q| !q.as_ref().is_ok_and(|q| q.graph_name.is_none())),
            )
        }
    }

    fn internal_named_graphs(
        &self,
    ) -> Box<dyn Iterator<Item = Result<D::InternalTerm, QueryEvaluationError>> + 'a> {
        if let Some(named_graphs) = &self.specification.named {
            Box::new(
                named_graphs
                    .iter()
                    .cloned()
                    .map(Ok)
                    .collect::<Vec<_>>()
                    .into_iter(),
            )
        } else {
            let cancellation_token = self.cancellation_token.clone();
            Box::new(self.dataset.internal_named_graphs().map(move |r| {
                cancellation_token.ensure_alive()?;
                r.map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
            }))
        }
    }

    fn contains_internal_graph_name(
        &self,
        graph_name: &D::InternalTerm,
    ) -> Result<bool, QueryEvaluationError> {
        if let Some(named_graphs) = &self.specification.named {
            Ok(named_graphs.contains(graph_name))
        } else {
            self.dataset
                .contains_internal_graph_name(graph_name)
                .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
        }
    }

    fn internalize_term(&self, term: Term) -> Result<D::InternalTerm, QueryEvaluationError> {
        self.cancellation_token.ensure_alive()?;
        self.dataset
            .internalize_term(term)
            .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
    }

    fn externalize_term(&self, term: D::InternalTerm) -> Result<Term, QueryEvaluationError> {
        self.dataset
            .externalize_term(term)
            .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
    }

    fn externalize_expression_term(
        &self,
        term: D::InternalTerm,
    ) -> Result<ExpressionTerm, QueryEvaluationError> {
        self.dataset
            .externalize_expression_term(term)
            .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
    }

    fn internalize_expression_term(
        &self,
        term: ExpressionTerm,
    ) -> Result<D::InternalTerm, QueryEvaluationError> {
        self.dataset
            .internalize_expression_term(term)
            .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
    }

    fn internal_term_effective_boolean_value(
        &self,
        term: D::InternalTerm,
    ) -> Result<Option<bool>, QueryEvaluationError> {
        self.dataset
            .internal_term_effective_boolean_value(term)
            .map_err(|e| QueryEvaluationError::Dataset(Box::new(e)))
    }
}

impl<'a, D: QueryableDataset<'a>> Clone for EvalDataset<'a, D> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            dataset: Rc::clone(&self.dataset),
            specification: self.specification.clone(),
            cancellation_token: self.cancellation_token.clone(),
            _lifetime: self._lifetime,
        }
    }
}

#[derive(Clone)]
struct EncodedDatasetSpec<T> {
    default: Option<Vec<Option<T>>>,
    named: Option<Vec<T>>,
}

pub struct InternalTuple<T> {
    inner: Vec<Option<T>>,
}

impl<T> InternalTuple<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Vec::with_capacity(capacity),
        }
    }

    pub fn capacity(&self) -> usize {
        self.inner.capacity()
    }

    pub fn contains(&self, index: usize) -> bool {
        self.inner.get(index).is_some_and(Option::is_some)
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.inner.get(index).unwrap_or(&None).as_ref()
    }
}

impl<T: Clone> InternalTuple<T> {
    pub fn iter(&self) -> impl Iterator<Item = Option<T>> + '_ {
        self.inner.iter().cloned()
    }

    pub fn set(&mut self, index: usize, value: T) {
        if self.inner.len() <= index {
            self.inner.resize(index + 1, None);
        }
        self.inner[index] = Some(value);
    }

    fn remove(&mut self, index: usize) {
        if let Some(value) = self.inner.get_mut(index) {
            *value = None;
        }
    }

    fn overwrite_from(&mut self, other: &Self) {
        for (index, value) in other.iter().enumerate() {
            if let Some(value) = value {
                self.set(index, value);
            }
        }
    }
}

impl<T: Clone + Eq> InternalTuple<T> {
    /// Joins this row of the right side with the `left` row that it started with, unless it has
    /// another value for one of the `compared` variables. Another value than in `globals` only
    /// counts if `compares_globals`: an update of RDFLib leaves such a row out, a query keeps it.
    fn join_with_left(
        mut self,
        left: &Self,
        compared: &[usize],
        globals: &Self,
        compares_globals: bool,
    ) -> Option<Self> {
        if compares_globals && self.contradicts(globals) {
            return None;
        }
        for (index, value) in left.inner.iter().enumerate() {
            let Some(value) = value else { continue };
            if self.get(index).is_some_and(|own| own != value)
                && compared.contains(&index)
                && !globals.contains(index)
            {
                return None;
            }
            // Equal terms can have a language tag in another case. RDFLib's queries return the
            // one of the left row.
            self.set(index, value.clone());
        }
        Some(self)
    }

    /// Whether this row has another value than an initial one.
    fn contradicts(&self, globals: &Self) -> bool {
        self.inner
            .iter()
            .zip(&globals.inner)
            .any(|(own, global)| own.is_some() && global.is_some() && own != global)
    }

    fn combine_with_rdflib(&self, other: &Self, globals: &Self) -> Option<Self> {
        // FrozenBindings.compatible iterates only the left explicit domain;
        // lookup on the right may read initBindings without extending its domain.
        for (index, value) in self.inner.iter().enumerate() {
            if let Some(value) = value
                && let Some(other_value) = other.get(index).or_else(|| globals.get(index))
                && value != other_value
            {
                return None;
            }
        }
        let mut result = self.clone();
        result.overwrite_from(other);
        Some(result)
    }

    pub fn combine_with(&self, other: &Self) -> Option<Self> {
        if self.inner.len() < other.inner.len() {
            let mut result = other.inner.clone();
            for (key, self_value) in self.inner.iter().enumerate() {
                if let Some(self_value) = self_value {
                    match &other.inner[key] {
                        Some(other_value) => {
                            if self_value != other_value {
                                return None;
                            }
                        }
                        None => result[key] = Some(self_value.clone()),
                    }
                }
            }
            Some(Self { inner: result })
        } else {
            let mut result = self.inner.clone();
            for (key, other_value) in other.inner.iter().enumerate() {
                if let Some(other_value) = other_value {
                    match &self.inner[key] {
                        Some(self_value) => {
                            if self_value != other_value {
                                return None;
                            }
                        }
                        None => result[key] = Some(other_value.clone()),
                    }
                }
            }
            Some(Self { inner: result })
        }
    }
}

impl<T: Clone> Clone for InternalTuple<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: Eq> PartialEq for InternalTuple<T> {
    #[inline]
    fn eq(&self, other: &InternalTuple<T>) -> bool {
        self.inner == other.inner
    }
}

impl<T: Eq> Eq for InternalTuple<T> {}

impl<T: Hash> Hash for InternalTuple<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.inner.hash(state)
    }
}

impl<T> IntoIterator for InternalTuple<T> {
    type Item = Option<T>;
    type IntoIter = std::vec::IntoIter<Option<T>>;

    fn into_iter(self) -> Self::IntoIter {
        self.inner.into_iter()
    }
}

type InternalTuplesIterator<'a, T> =
    Box<dyn Iterator<Item = Result<InternalTuple<T>, QueryEvaluationError>> + 'a>;

pub struct SimpleEvaluator<'a, D: QueryableDataset<'a>> {
    dataset: EvalDataset<'a, D>,
    base_iri: Option<Arc<Iri<String>>>,
    /// NOW() for this evaluation: read once on first use, shared by every clone.
    now: Rc<OnceCell<DateTime>>,
    service_handler: Rc<ServiceHandlerRegistry>,
    custom_functions: Rc<CustomFunctionRegistry>,
    custom_aggregate_functions: Rc<CustomAggregateFunctionRegistry>,
    run_stats: bool,
    initial_bindings: Option<Arc<HashMap<Variable, Term>>>,
    /// The values that take the place of variables in the whole query.
    substitutions: Rc<[(Variable, D::InternalTerm)]>,
    /// The row for which the EXISTS around this pattern is evaluated.
    outer_row: Option<OuterRow<D::InternalTerm>>,
    /// Whether conditions do not see the hidden values of that row, as in RDFLib.
    rdflib_exists_conditions: bool,
    /// While an aggregate is prepared. It always sees the hidden values.
    in_aggregate: Cell<bool>,
    explain: bool,
    is_update: bool,
    /// Whether the pattern being prepared is on the right of a MINUS of a query with initial values.
    in_given_minus: Cell<bool>,
    /// Whether it is on the right of any MINUS.
    in_minus: Cell<bool>,
    /// While the pattern of a subquery is prepared that sees outer values which it should not.
    in_correlated_subquery: Cell<bool>,
    /// The names of the last MINUS, for one around it.
    used_names: Cell<Option<UsedNames>>,
    active_graphs: ActiveGraphs<D::InternalTerm>,
    /// While the OPTIONALs of a nested group are prepared that an update also evaluates alone.
    wanted: WantedCell<D::InternalTerm>,
}

impl<'a, D: QueryableDataset<'a>> SimpleEvaluator<'a, D> {
    pub fn new(
        dataset: D,
        base_iri: Option<Arc<Iri<String>>>,
        service_handler: Rc<ServiceHandlerRegistry>,
        custom_functions: Rc<CustomFunctionRegistry>,
        custom_aggregate_functions: Rc<CustomAggregateFunctionRegistry>,
        cancellation_token: CancellationToken,
        dataset_spec: QueryDatasetSpecification,
        run_stats: bool,
        explain: bool,
    ) -> Result<Self, QueryEvaluationError> {
        Ok(Self {
            dataset: EvalDataset::new(dataset, dataset_spec, cancellation_token)?,
            base_iri,
            now: Rc::default(),
            service_handler,
            custom_functions,
            custom_aggregate_functions,
            run_stats,
            initial_bindings: None,
            substitutions: Rc::default(),
            outer_row: None,
            rdflib_exists_conditions: false,
            in_aggregate: Cell::new(false),
            explain,
            is_update: false,
            in_given_minus: Cell::new(false),
            in_minus: Cell::new(false),
            in_correlated_subquery: Cell::new(false),
            used_names: Cell::new(None),
            active_graphs: ActiveGraphs::default(),
            wanted: WantedCell::default(),
        })
    }

    /// Evaluate the pattern of an update. Its joins compare initial values too, as in RDFLib.
    pub(crate) fn for_update(mut self) -> Self {
        self.is_update = true;
        self
    }

    pub(crate) fn with_rdflib_exists_conditions(mut self, asked: bool) -> Self {
        self.rdflib_exists_conditions = asked;
        self
    }

    pub(crate) fn with_initial_bindings(
        mut self,
        bindings: Option<Arc<HashMap<Variable, Term>>>,
    ) -> Self {
        self.initial_bindings = bindings;
        self
    }

    pub(crate) fn with_substitutions(
        mut self,
        substitutions: &HashMap<Variable, Term>,
    ) -> Result<Self, QueryEvaluationError> {
        self.substitutions = substitutions
            .iter()
            .map(|(variable, value)| Ok((variable.clone(), self.encode_term(value.clone())?)))
            .collect::<Result<_, QueryEvaluationError>>()?;
        Ok(self)
    }

    fn has_initial_values(&self) -> bool {
        self.initial_bindings
            .as_ref()
            .is_some_and(|initial| !initial.is_empty())
    }

    /// The value that the outer row of EXISTS has for a variable which the subquery around
    /// this pattern does not return.
    fn hidden_value(&self, variable: &Variable) -> Option<OuterValues<D::InternalTerm>> {
        let outer_row = self.outer_row.as_ref()?;
        let is_given = self.substitutions.iter().any(|(name, _)| name == variable);
        (!is_given && outer_row.hides(variable)).then(|| outer_row.values_of(once(variable)))
    }

    /// Prepares expressions over a pattern. After grouping, a key has the value of its group, so
    /// nothing hides it.
    #[inline(never)]
    fn over_groups<T>(&self, mut pattern: &GraphPattern, prepare: impl FnOnce() -> T) -> T {
        let Some(outer_row) = &self.outer_row else {
            return prepare();
        };
        while let GraphPattern::Filter { inner, .. }
        | GraphPattern::RdfLibFilter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::OrderBy { inner, .. } = pattern
        {
            pattern = inner;
        }
        let keys: &[Variable] = match pattern {
            GraphPattern::Group { variables, .. } => variables,
            _ => &[],
        };
        let around = outer_row.enter_groups(keys);
        let prepared = prepare();
        outer_row.leave_subquery(around);
        prepared
    }

    /// Starts a pattern in a subquery inside EXISTS with the hidden values of its variables.
    #[inline(never)]
    fn with_hidden_values(
        &self,
        outer_row: &OuterRow<D::InternalTerm>,
        pattern: &GraphPattern,
        evaluator: InternalTupleEvaluator<'a, D::InternalTerm>,
        encoded_variables: &mut Vec<Variable>,
    ) -> InternalTupleEvaluator<'a, D::InternalTerm> {
        let mut hidden = Vec::new(); // bounded: the variables of one pattern.
        pattern.lookup_used_variables(&mut |variable| {
            if outer_row.hides(variable)
                && !hidden.contains(&variable)
                && self.active_graphs.of_variable(variable).is_none()
            {
                hidden.push(variable);
            }
        });
        if hidden.is_empty() {
            return evaluator;
        }
        let positions = hidden
            .iter()
            .map(|variable| encode_variable(encoded_variables, variable))
            .collect::<Rc<[_]>>(); // bounded: the variables of one pattern.
        let outer = outer_row.values_of(hidden.into_iter());
        Rc::new(move |mut from| {
            for (place, position) in positions.iter().enumerate() {
                let Some(value) = outer.value(place) else {
                    continue;
                };
                match from.get(*position) {
                    None => from.set(*position, value),
                    // Another part of the subquery gives the variable another value.
                    Some(other) if *other != value => return Box::new(empty()),
                    Some(_) => (),
                }
            }
            evaluator(from)
        })
    }

    fn encode_bindings(
        &self,
        variables: &[Variable],
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> Result<InternalTuple<D::InternalTerm>, QueryEvaluationError> {
        let mut tuple = encode_initial_bindings(&self.dataset, variables, substitutions)?;
        if let Some(bindings) = &self.initial_bindings {
            for (variable, value) in bindings.iter() {
                if let Some(index) = variables.iter().position(|candidate| candidate == variable)
                    && tuple.get(index).is_none()
                {
                    tuple.set(index, self.dataset.internalize_term(value.clone())?);
                }
            }
        }
        Ok(tuple)
    }

    pub fn evaluate_select(
        &self,
        pattern: &GraphPattern,
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> (
        Result<QuerySolutionIter<'a>, QueryEvaluationError>,
        Rc<EvalNodeWithStats>,
    ) {
        let mut variables = self
            .initial_bindings
            .iter()
            .flat_map(|bindings| bindings.keys().cloned())
            .collect::<Vec<_>>();
        let (eval, stats) = self.graph_pattern_evaluator(pattern, &mut variables);
        let eval = match eval {
            Ok(e) => e,
            Err(e) => return (Err(e), stats),
        };
        // bounded: caller-supplied substitution parameters, never query results.
        let substitutions = substitutions.into_iter().collect::<Vec<_>>();
        if self.initial_bindings.is_some()
            && let Some((variable, _)) = substitutions
                .iter()
                .find(|(variable, _)| !select_projection(pattern).contains(variable))
        {
            return (
                Err(QueryEvaluationError::NotExistingSubstitutedVariable(
                    variable.clone(),
                )),
                stats,
            );
        }
        let from = match self.encode_bindings(&variables, substitutions) {
            Ok(from) => from,
            Err(e) => return (Err(e), stats),
        };
        if self.initial_bindings.is_some() {
            let output = select_projection(pattern);
            let positions = output
                .iter()
                .map(|variable| {
                    variables
                        .iter()
                        .position(|candidate| candidate == variable)
                        .expect("projected variable has an encoded position")
                })
                .collect::<Vec<_>>();
            return (
                Ok(decode_bindings(
                    self.dataset.clone(),
                    project_tuples(eval(from), positions),
                    Arc::from(output),
                )),
                stats,
            );
        }
        (
            Ok(decode_bindings(
                self.dataset.clone(),
                eval(from),
                Arc::from(variables),
            )),
            stats,
        )
    }

    pub fn evaluate_ask(
        &self,
        pattern: &GraphPattern,
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> (Result<bool, QueryEvaluationError>, Rc<EvalNodeWithStats>) {
        let mut variables = self
            .initial_bindings
            .iter()
            .flat_map(|bindings| bindings.keys().cloned())
            .collect::<Vec<_>>();
        let (eval, stats) = self.graph_pattern_evaluator(pattern, &mut variables);
        let eval = match eval {
            Ok(e) => e,
            Err(e) => return (Err(e), stats),
        };
        let from = match self.encode_bindings(&variables, substitutions) {
            Ok(from) => from,
            Err(e) => return (Err(e), stats),
        };
        // We apply the same table as the or operation:
        // we return true if we get any valid tuple, an error if we get an error and false otherwise
        let mut error = None;
        for solution in eval(from) {
            if let Err(e) = solution {
                // We keep the first error
                error.get_or_insert(e);
            } else {
                // We have found a valid tuple
                return (Ok(true), stats);
            }
        }
        (
            if let Some(e) = error {
                Err(e)
            } else {
                Ok(false)
            },
            stats,
        )
    }

    pub fn evaluate_construct(
        &self,
        pattern: &GraphPattern,
        template: &[TriplePattern],
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> (
        Result<QueryTripleIter<'a>, QueryEvaluationError>,
        Rc<EvalNodeWithStats>,
    ) {
        self.evaluate_construct_projected(pattern, template, substitutions, StrictConstruct)
    }

    pub(crate) fn evaluate_construct_projected<P: ConstructProjection<'a, D>>(
        &self,
        pattern: &GraphPattern,
        template: &[TriplePattern],
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
        projection: P,
    ) -> (
        Result<QueryTripleIter<'a, P::Output>, QueryEvaluationError>,
        Rc<EvalNodeWithStats>,
    ) {
        let mut variables = self
            .initial_bindings
            .iter()
            .flat_map(|bindings| bindings.keys().cloned())
            .collect::<Vec<_>>();
        let (eval, stats) = self.graph_pattern_evaluator(pattern, &mut variables);
        let eval = match eval {
            Ok(e) => e,
            Err(e) => return (Err(e), stats),
        };
        let mut bnodes = Vec::new();
        let template = template
            .iter()
            .filter_map(|t| {
                Some(TripleTemplate {
                    subject: TripleTemplateValue::from_term_or_variable(
                        &t.subject,
                        &mut variables,
                        &mut bnodes,
                    )?,
                    predicate: TripleTemplateValue::from_named_node_or_variable(
                        &t.predicate,
                        &mut variables,
                    ),
                    object: TripleTemplateValue::from_term_or_variable(
                        &t.object,
                        &mut variables,
                        &mut bnodes,
                    )?,
                })
            })
            .collect::<Vec<_>>();
        let mut constant_ids = FxHashMap::default();
        for triple in &template {
            for value in [&triple.subject, &triple.predicate, &triple.object] {
                if let TripleTemplateValue::Constant(term) = value {
                    let next_id = constant_ids.len();
                    constant_ids.entry(term.clone()).or_insert(next_id);
                }
            }
        }
        let from = match self.encode_bindings(&variables, substitutions) {
            Ok(from) => from,
            Err(e) => return (Err(e), stats),
        };
        (
            Ok(QueryTripleIter::new(ConstructIterator::<_, P> {
                eval: self.clone(),
                projection,
                iter: eval(from),
                template,
                buffered_results: Vec::default(),
                already_emitted_results: ConstructCache::default(),
                seen_terms: FxHashMap::default(),
                constant_ids,
                bnodes: Vec::default(),
            })),
            stats,
        )
    }

    pub fn evaluate_describe(
        &self,
        pattern: &GraphPattern,
        substitutions: impl IntoIterator<Item = (Variable, Term)>,
    ) -> (
        Result<QueryTripleIter<'a>, QueryEvaluationError>,
        Rc<EvalNodeWithStats>,
    ) {
        let mut variables = self
            .initial_bindings
            .iter()
            .flat_map(|bindings| bindings.keys().cloned())
            .collect::<Vec<_>>();
        let (eval, stats) = self.graph_pattern_evaluator(pattern, &mut variables);
        let eval = match eval {
            Ok(e) => e,
            Err(e) => return (Err(e), stats),
        };
        let from = match self.encode_bindings(&variables, substitutions) {
            Ok(from) => from,
            Err(e) => return (Err(e), stats),
        };
        let tuples_to_describe = if self.initial_bindings.is_some() {
            let positions = select_projection(pattern)
                .iter()
                .map(|variable| {
                    variables
                        .iter()
                        .position(|candidate| candidate == variable)
                        .expect("described variable has an encoded position")
                })
                .collect();
            project_tuples(eval(from), positions)
        } else {
            eval(from)
        };
        (
            Ok(QueryTripleIter::new(DescribeIterator {
                eval: self.clone(),
                tuples_to_describe,
                nodes_described: FxHashSet::default(),
                nodes_to_describe: Vec::default(),
                quads: Box::new(empty()),
            })),
            stats,
        )
    }

    pub fn graph_pattern_evaluator(
        &self,
        pattern: &GraphPattern,
        encoded_variables: &mut Vec<Variable>,
    ) -> (
        Result<InternalTupleEvaluator<'a, D::InternalTerm>, QueryEvaluationError>,
        Rc<EvalNodeWithStats>,
    ) {
        let mut stat_children = Vec::new();
        self.leave_wanted(pattern);
        let evaluator =
            self.build_graph_pattern_evaluator(pattern, encoded_variables, &mut stat_children);
        let stats = Rc::new(EvalNodeWithStats {
            // Formatting recurses per IN item, so only when explaining.
            label: if self.explain {
                eval_node_label(pattern)
            } else {
                String::new()
            },
            children: stat_children,
            exec_count: Cell::new(0),
            exec_duration: Cell::new(self.run_stats.then(DayTimeDuration::default)),
        });
        let mut evaluator = match evaluator {
            Ok(e) => e,
            Err(e) => return (Err(e), stats),
        };
        if let GraphPattern::QuadPattern { .. }
        | GraphPattern::Path { .. }
        | GraphPattern::Graph { .. }
        | GraphPattern::Values { .. } = pattern
            && let Some(outer_row) = &self.outer_row
        {
            evaluator = self.with_hidden_values(outer_row, pattern, evaluator, encoded_variables);
        }
        if self.run_stats {
            let stats = Rc::clone(&stats);
            evaluator = Rc::new(move |tuple| {
                let start = Timer::now();
                let inner = evaluator(tuple);
                let duration = start.elapsed();
                stats.exec_duration.set(
                    stats
                        .exec_duration
                        .get()
                        .and_then(|d| d.checked_add(duration?)),
                );
                Box::new(StatsIterator {
                    inner,
                    stats: Rc::clone(&stats),
                })
            })
        }
        (Ok(evaluator), stats)
    }

    fn graph_name_selector(
        &self,
        graph_name: &NamedNodePattern,
        encoded_variables: &mut Vec<Variable>,
    ) -> Result<TupleSelector<D::InternalTerm>, QueryEvaluationError> {
        if let Some(graph) = self.active_graphs.find(graph_name) {
            return Ok(TupleSelector::ActiveGraph(graph));
        }
        TupleSelector::from_named_node_pattern(graph_name, encoded_variables, &self.dataset)
    }

    fn build_graph_pattern_evaluator(
        &self,
        pattern: &GraphPattern,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<InternalTupleEvaluator<'a, D::InternalTerm>, QueryEvaluationError> {
        Ok(match pattern {
            GraphPattern::Values {
                variables,
                bindings,
            } => {
                let encoding = variables
                    .iter()
                    .map(|v| encode_variable(encoded_variables, v))
                    .collect::<Vec<_>>();
                let encoded_tuples = bindings
                    .iter()
                    .map(|row| {
                        let mut result = InternalTuple::with_capacity(variables.len());
                        for (key, value) in row.iter().enumerate() {
                            if let Some(term) = value {
                                result.set(
                                    encoding[key],
                                    match term {
                                        GroundTerm::NamedNode(node) => {
                                            self.encode_term(node.clone())
                                        }
                                        GroundTerm::Literal(literal) => {
                                            self.encode_term(literal.clone())
                                        }
                                        #[cfg(feature = "sparql-12")]
                                        GroundTerm::Triple(triple) => self.encode_triple(triple),
                                    }?,
                                );
                            }
                        }
                        Ok(result)
                    })
                    .collect::<Result<Vec<_>, QueryEvaluationError>>()?;
                Rc::new(move |from| {
                    Box::new(
                        encoded_tuples
                            .iter()
                            .filter_map(move |t| t.combine_with(&from))
                            .map(Ok)
                            .collect::<Vec<_>>()
                            .into_iter(),
                    )
                })
            }
            GraphPattern::QuadPattern {
                subject,
                predicate,
                object,
                graph_name,
            } => {
                let subject_selector = TupleSelector::from_ground_term_pattern(
                    subject,
                    encoded_variables,
                    &self.dataset,
                )?;
                let predicate_selector = TupleSelector::from_named_node_pattern(
                    predicate,
                    encoded_variables,
                    &self.dataset,
                )?;
                let object_selector = TupleSelector::from_ground_term_pattern(
                    object,
                    encoded_variables,
                    &self.dataset,
                )?;
                let graph_name_selector = if let Some(graph_name) = graph_name.as_ref() {
                    Some(self.graph_name_selector(graph_name, encoded_variables)?)
                } else {
                    None
                };
                let dataset = self.dataset.clone();
                Rc::new(move |from| {
                    let input_subject = match subject_selector.get_pattern_value(
                        &from,
                        #[cfg(feature = "sparql-12")]
                        &dataset,
                    ) {
                        Ok(value) => value,
                        Err(e) => return Box::new(once(Err(e))),
                    };
                    let input_predicate = match predicate_selector.get_pattern_value(
                        &from,
                        #[cfg(feature = "sparql-12")]
                        &dataset,
                    ) {
                        Ok(value) => value,
                        Err(e) => return Box::new(once(Err(e))),
                    };
                    let input_object = match object_selector.get_pattern_value(
                        &from,
                        #[cfg(feature = "sparql-12")]
                        &dataset,
                    ) {
                        Ok(value) => value,
                        Err(e) => return Box::new(once(Err(e))),
                    };
                    let input_graph_name = if let Some(graph_name_selector) = &graph_name_selector {
                        match graph_name_selector.get_pattern_value(
                            &from,
                            #[cfg(feature = "sparql-12")]
                            &dataset,
                        ) {
                            Ok(value) => value,
                            Err(e) => return Box::new(once(Err(e))),
                        }
                        .map(Some)
                    } else {
                        Some(None) // default graph
                    };
                    let iter = dataset.internal_quads_for_pattern(
                        input_subject.as_ref(),
                        input_predicate.as_ref(),
                        input_object.as_ref(),
                        input_graph_name.as_ref().map(|g| g.as_ref()),
                    );
                    let subject_selector = subject_selector.clone();
                    let predicate_selector = predicate_selector.clone();
                    let object_selector = object_selector.clone();
                    let graph_name_selector = graph_name_selector.clone();
                    #[cfg(feature = "sparql-12")]
                    let dataset = dataset.clone();
                    Box::new(
                        iter.map(move |quad| {
                            let quad = quad?;
                            let mut new_tuple = from.clone();
                            if !put_pattern_value::<D>(
                                &subject_selector,
                                quad.subject,
                                &mut new_tuple,
                                #[cfg(feature = "sparql-12")]
                                &dataset,
                            )? {
                                return Ok(None);
                            }
                            if !put_pattern_value::<D>(
                                &predicate_selector,
                                quad.predicate,
                                &mut new_tuple,
                                #[cfg(feature = "sparql-12")]
                                &dataset,
                            )? {
                                return Ok(None);
                            }
                            if !put_pattern_value::<D>(
                                &object_selector,
                                quad.object,
                                &mut new_tuple,
                                #[cfg(feature = "sparql-12")]
                                &dataset,
                            )? {
                                return Ok(None);
                            }
                            if let Some(graph_name_selector) = &graph_name_selector {
                                let Some(quad_graph_name) = quad.graph_name else {
                                    return Err(QueryEvaluationError::UnexpectedDefaultGraph);
                                };
                                if !put_pattern_value::<D>(
                                    graph_name_selector,
                                    quad_graph_name,
                                    &mut new_tuple,
                                    #[cfg(feature = "sparql-12")]
                                    &dataset,
                                )? {
                                    return Ok(None);
                                }
                            }
                            Ok(Some(new_tuple))
                        })
                        .filter_map(Result::transpose),
                    )
                })
            }
            GraphPattern::Path {
                subject,
                path,
                object,
                graph_name,
            } => {
                let subject_selector = TupleSelector::from_ground_term_pattern(
                    subject,
                    encoded_variables,
                    &self.dataset,
                )?;
                let path = self.encode_property_path(path)?;
                let object_selector = TupleSelector::from_ground_term_pattern(
                    object,
                    encoded_variables,
                    &self.dataset,
                )?;
                let graph_name_selector = if let Some(graph_name) = graph_name.as_ref() {
                    Some(self.graph_name_selector(graph_name, encoded_variables)?)
                } else {
                    None
                };
                let given = self.encode_bindings(encoded_variables, [])?;
                let fixed_ends = [&subject_selector, &object_selector]
                    .into_iter()
                    .filter_map(|end| match end {
                        TupleSelector::Constant(term) => Some(term.clone()),
                        TupleSelector::Variable(variable) => given.get(*variable).cloned(),
                        TupleSelector::ActiveGraph(_) => None, // Never an end of a path.
                        #[cfg(feature = "sparql-12")]
                        TupleSelector::TriplePattern(_) => None,
                    })
                    .chain(self.substitutions.iter().filter_map(|(variable, value)| {
                        [subject, object]
                            .into_iter()
                            .any(|end| {
                                matches!(end, GroundTermPattern::Variable(name) if name == variable)
                            })
                            .then(|| value.clone())
                    }))
                    .collect::<Rc<[_]>>();
                let outer_ends = self.outer_row.as_ref().map(|outer| {
                    outer.values_of([subject, object].into_iter().filter_map(|end| match end {
                        GroundTermPattern::Variable(variable) => Some(variable),
                        _ => None,
                    }))
                });
                let dataset = self.dataset.clone();
                Rc::new(move |from| {
                    let input_subject = match subject_selector.get_pattern_value(
                        &from,
                        #[cfg(feature = "sparql-12")]
                        &dataset,
                    ) {
                        Ok(value) => value,
                        Err(e) => return Box::new(once(Err(e))),
                    };
                    let path_eval = PathEvaluator {
                        dataset: dataset.clone(),
                        fixed_ends: outer_ends.as_ref().map_or_else(
                            || Rc::clone(&fixed_ends),
                            |outer| outer.with(&fixed_ends),
                        ),
                    };
                    let input_object = match object_selector.get_pattern_value(
                        &from,
                        #[cfg(feature = "sparql-12")]
                        &dataset,
                    ) {
                        Ok(value) => value,
                        Err(e) => return Box::new(once(Err(e))),
                    };
                    let input_graph_name = if let Some(graph_name_selector) = &graph_name_selector {
                        match graph_name_selector.get_pattern_value(
                            &from,
                            #[cfg(feature = "sparql-12")]
                            &dataset,
                        ) {
                            Ok(value) => value,
                            Err(e) => return Box::new(once(Err(e))),
                        }
                        .map(Some)
                    } else {
                        Some(None) // default graph
                    };
                    match (input_subject, input_object, input_graph_name) {
                        (Some(input_subject), Some(input_object), Some(input_graph_name)) => {
                            match path_eval.eval_closed_in_graph(
                                &path,
                                &input_subject,
                                &input_object,
                                input_graph_name.as_ref(),
                            ) {
                                Ok(true) => Box::new(once(Ok(from))),
                                Ok(false) => Box::new(empty()),
                                Err(e) => Box::new(once(Err(e))),
                            }
                        }
                        (Some(input_subject), None, Some(input_graph_name)) => {
                            let object_selector = object_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_from_in_graph(
                                        &path,
                                        &input_subject,
                                        input_graph_name.as_ref(),
                                    )
                                    .map(move |o| {
                                        let o = o?;
                                        let mut new_tuple = from.clone();
                                        if !put_pattern_value::<D>(
                                            &object_selector,
                                            o,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                        (None, Some(input_object), Some(input_graph_name)) => {
                            let subject_selector = subject_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_to_in_graph(
                                        &path,
                                        &input_object,
                                        input_graph_name.as_ref(),
                                    )
                                    .map(move |s| {
                                        let s = s?;
                                        let mut new_tuple = from.clone();
                                        if !put_pattern_value::<D>(
                                            &subject_selector,
                                            s,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                        (None, None, Some(input_graph_name)) => {
                            let subject_selector = subject_selector.clone();
                            let object_selector = object_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_open_in_graph(&path, input_graph_name.as_ref())
                                    .map(move |t| {
                                        let (s, o) = t?;
                                        let mut new_tuple = from.clone();
                                        if !put_pattern_value::<D>(
                                            &subject_selector,
                                            s,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        if !put_pattern_value::<D>(
                                            &object_selector,
                                            o,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                        (Some(input_subject), Some(input_object), None) => {
                            let graph_name_selector = graph_name_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_closed_in_unknown_graph(
                                        &path,
                                        &input_subject,
                                        &input_object,
                                    )
                                    .map(move |g| {
                                        let g = g?;
                                        let mut new_tuple = from.clone();
                                        if let Some(graph_name_selector) = &graph_name_selector {
                                            let Some(g) = g else {
                                                return Err(
                                                    QueryEvaluationError::UnexpectedDefaultGraph,
                                                );
                                            };
                                            if !put_pattern_value::<D>(
                                                graph_name_selector,
                                                g,
                                                &mut new_tuple,
                                                #[cfg(feature = "sparql-12")]
                                                &dataset,
                                            )? {
                                                return Ok(None);
                                            }
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                        (Some(input_subject), None, None) => {
                            let object_selector = object_selector.clone();
                            let graph_name_selector = graph_name_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_from_in_unknown_graph(&path, &input_subject)
                                    .map(move |t| {
                                        let (o, g) = t?;
                                        let mut new_tuple = from.clone();
                                        if !put_pattern_value::<D>(
                                            &object_selector,
                                            o,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        if let Some(graph_name_selector) = &graph_name_selector {
                                            let Some(g) = g else {
                                                return Err(
                                                    QueryEvaluationError::UnexpectedDefaultGraph,
                                                );
                                            };
                                            if !put_pattern_value::<D>(
                                                graph_name_selector,
                                                g,
                                                &mut new_tuple,
                                                #[cfg(feature = "sparql-12")]
                                                &dataset,
                                            )? {
                                                return Ok(None);
                                            }
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                        (None, Some(input_object), None) => {
                            let subject_selector = subject_selector.clone();
                            let graph_name_selector = graph_name_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_to_in_unknown_graph(&path, &input_object)
                                    .map(move |t| {
                                        let (s, g) = t?;
                                        let mut new_tuple = from.clone();
                                        if !put_pattern_value::<D>(
                                            &subject_selector,
                                            s,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        if let Some(graph_name_selector) = &graph_name_selector {
                                            let Some(g) = g else {
                                                return Err(
                                                    QueryEvaluationError::UnexpectedDefaultGraph,
                                                );
                                            };
                                            if !put_pattern_value::<D>(
                                                graph_name_selector,
                                                g,
                                                &mut new_tuple,
                                                #[cfg(feature = "sparql-12")]
                                                &dataset,
                                            )? {
                                                return Ok(None);
                                            }
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                        (None, None, None) => {
                            let subject_selector = subject_selector.clone();
                            let object_selector = object_selector.clone();
                            let graph_name_selector = graph_name_selector.clone();
                            #[cfg(feature = "sparql-12")]
                            let dataset = dataset.clone();
                            Box::new(
                                path_eval
                                    .eval_open_in_unknown_graph(&path)
                                    .map(move |t| {
                                        let (s, o, g) = t?;
                                        let mut new_tuple = from.clone();
                                        if !put_pattern_value::<D>(
                                            &subject_selector,
                                            s,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        if !put_pattern_value::<D>(
                                            &object_selector,
                                            o,
                                            &mut new_tuple,
                                            #[cfg(feature = "sparql-12")]
                                            &dataset,
                                        )? {
                                            return Ok(None);
                                        }
                                        if let Some(graph_name_selector) = &graph_name_selector {
                                            let Some(g) = g else {
                                                return Err(
                                                    QueryEvaluationError::UnexpectedDefaultGraph,
                                                );
                                            };
                                            if !put_pattern_value::<D>(
                                                graph_name_selector,
                                                g,
                                                &mut new_tuple,
                                                #[cfg(feature = "sparql-12")]
                                                &dataset,
                                            )? {
                                                return Ok(None);
                                            }
                                        }
                                        Ok(Some(new_tuple))
                                    })
                                    .filter_map(Result::transpose),
                            )
                        }
                    }
                })
            }
            GraphPattern::Graph { graph_name } => {
                let graph_name_selector =
                    self.graph_name_selector(graph_name, encoded_variables)?;
                let dataset = self.dataset.clone();
                Rc::new(move |from| {
                    let input_graph_name = match graph_name_selector.get_pattern_value(
                        &from,
                        #[cfg(feature = "sparql-12")]
                        &dataset,
                    ) {
                        Ok(value) => value,
                        Err(e) => return Box::new(once(Err(e))),
                    };
                    if let Some(input_graph_name) = input_graph_name {
                        match dataset.contains_internal_graph_name(&input_graph_name) {
                            Ok(true) => Box::new(once(Ok(from))),
                            Ok(false) => Box::new(empty()),
                            Err(e) => Box::new(once(Err(e))),
                        }
                    } else {
                        let graph_name_selector = graph_name_selector.clone();
                        #[cfg(feature = "sparql-12")]
                        let dataset = dataset.clone();
                        Box::new(
                            dataset
                                .internal_named_graphs()
                                .map(move |graph_name| {
                                    let graph_name = graph_name?;
                                    let mut new_tuple = from.clone();
                                    if !put_pattern_value::<D>(
                                        &graph_name_selector,
                                        graph_name,
                                        &mut new_tuple,
                                        #[cfg(feature = "sparql-12")]
                                        &dataset,
                                    )? {
                                        return Ok(None);
                                    }
                                    Ok(Some(new_tuple))
                                })
                                .filter_map(Result::transpose),
                        )
                    }
                })
            }
            GraphPattern::PerGraph {
                variable,
                graph,
                hidden,
                inner,
            } => {
                let hidden = hidden
                    .iter()
                    .map(|variable| encode_variable(encoded_variables, variable))
                    .collect();
                let name = encode_variable(encoded_variables, variable);
                let (active, (group, stats)) = self.active_graphs.within(graph, || {
                    self.graph_pattern_evaluator(inner, encoded_variables)
                });
                stat_children.push(stats);
                // RDFLib gives every pattern the initial values. Outside its evaluation order a
                // given value is part of the row, and `hidden` has the names to leave out.
                let sees_name = self
                    .initial_bindings
                    .as_ref()
                    .is_none_or(|initial| initial.contains_key(variable));
                per_graph::evaluator(
                    self.dataset.clone(),
                    group?,
                    active,
                    name,
                    sees_name,
                    self.hidden_value(variable),
                    hidden,
                )
            }
            GraphPattern::Join {
                left,
                right,
                algorithm,
            } => {
                let (left, left_stats) = self.graph_pattern_evaluator(left, encoded_variables);
                stat_children.push(left_stats);
                let wanted = self.enter_wanted(algorithm, encoded_variables);
                let (right, right_stats) = self.graph_pattern_evaluator(right, encoded_variables);
                stat_children.push(right_stats);
                let left = left?;
                let right = right?;

                if let JoinAlgorithm::RdfLibLazy(join) = algorithm {
                    return self.lazy_join((left, right), join, wanted, encoded_variables);
                }

                match algorithm {
                    JoinAlgorithm::RdfLibLazy { .. } => {
                        unreachable!("correlated join handled above")
                    }
                    JoinAlgorithm::RdfLibIndependent => {
                        let globals = self.encode_bindings(encoded_variables, [])?;
                        Rc::new(move |from| {
                            let mut errors = Vec::new();
                            let built = right(from.clone())
                                .filter_map(|row| match row {
                                    Ok(row) => Some(row),
                                    Err(error) => {
                                        errors.push(Err(error));
                                        None
                                    }
                                })
                                .collect::<FxHashSet<_>>()
                                .into_iter()
                                .collect::<Vec<_>>();
                            if built.is_empty() && errors.is_empty() {
                                return Box::new(empty());
                            }
                            Box::new(CartesianProductJoinIterator {
                                probe_iter: left(from).peekable(),
                                built,
                                buffered_results: errors,
                                rdflib_globals: Some(globals.clone()),
                            })
                        })
                    }
                    JoinAlgorithm::HashBuildLeftProbeRight { keys } => {
                        let build = left;
                        let probe = right;
                        if keys.is_empty() {
                            // Cartesian product
                            Rc::new(move |from| {
                                let mut errors = Vec::default();
                                let built_values = build(from.clone())
                                    .filter_map(|result| match result {
                                        Ok(result) => Some(result),
                                        Err(error) => {
                                            errors.push(Err(error));
                                            None
                                        }
                                    })
                                    .collect::<Vec<_>>();
                                if built_values.is_empty() && errors.is_empty() {
                                    // We don't bother to execute the other side
                                    return Box::new(empty());
                                }
                                let mut probe_iter = probe(from).peekable();
                                if probe_iter.peek().is_none() {
                                    // We know it's empty and can discard errors
                                    return Box::new(empty());
                                }
                                Box::new(CartesianProductJoinIterator {
                                    probe_iter,
                                    built: built_values,
                                    buffered_results: errors,
                                    rdflib_globals: None,
                                })
                            })
                        } else {
                            // Real hash join
                            let keys = keys
                                .iter()
                                .map(|v| encode_variable(encoded_variables, v))
                                .collect::<Vec<_>>();
                            Rc::new(move |from| {
                                let mut errors = Vec::default();
                                let mut built_values = InternalTupleSet::new(keys.clone());
                                built_values.extend(build(from.clone()).filter_map(|result| {
                                    match result {
                                        Ok(result) => Some(result),
                                        Err(error) => {
                                            errors.push(Err(error));
                                            None
                                        }
                                    }
                                }));
                                if built_values.is_empty() && errors.is_empty() {
                                    // We don't bother to execute the other side
                                    return Box::new(empty());
                                }
                                let mut probe_iter = probe(from).peekable();
                                if probe_iter.peek().is_none() {
                                    // We know it's empty and can discard errors
                                    return Box::new(empty());
                                }
                                Box::new(HashJoinIterator {
                                    probe_iter,
                                    built: built_values,
                                    buffered_results: errors,
                                })
                            })
                        }
                    }
                }
            }
            #[cfg(feature = "sep-0006")]
            GraphPattern::Lateral { left, right } => {
                let (left, left_stats) = self.graph_pattern_evaluator(left, encoded_variables);
                stat_children.push(left_stats);
                let left = left?;

                if let GraphPattern::LeftJoin {
                    left: nested_left,
                    right: nested_right,
                    expression,
                    ..
                } = right.as_ref()
                {
                    if nested_left.is_empty_singleton() {
                        // We are in a ForLoopLeftJoin
                        let right =
                            GraphPattern::filter(nested_right.as_ref().clone(), expression.clone());
                        let (right, right_stats) =
                            self.graph_pattern_evaluator(&right, encoded_variables);
                        stat_children.push(right_stats);
                        let right = right?;
                        return Ok(Rc::new(move |from| {
                            Box::new(ForLoopLeftJoinIterator {
                                right_evaluator: Rc::clone(&right),
                                left_iter: left(from),
                                current_right: Box::new(empty()),
                                left_tuple_to_yield: None,
                            })
                        }));
                    }
                }
                let (right, right_stats) = self.graph_pattern_evaluator(right, encoded_variables);
                stat_children.push(right_stats);
                let right = right?;
                Rc::new(move |from| {
                    let right = Rc::clone(&right);
                    Box::new(left(from).flat_map(move |t| match t {
                        Ok(t) => right(t),
                        Err(e) => Box::new(once(Err(e))),
                    }))
                })
            }
            GraphPattern::Minus { left, right, .. } => {
                return self.minus(pattern, left, right, encoded_variables, stat_children);
            }
            GraphPattern::LeftJoin {
                left,
                right,
                expression,
                algorithm,
            } => {
                let wanted = self.wanted_of_optional(right, encoded_variables);
                let (left, left_stats) = self.graph_pattern_evaluator(left, encoded_variables);
                stat_children.push(left_stats);
                let (right, right_stats) = self.graph_pattern_evaluator(right, encoded_variables);
                stat_children.push(right_stats);
                let left = left?;
                let right = right?;
                let expression = self.effective_boolean_value_expression_evaluator(
                    expression,
                    encoded_variables,
                    stat_children,
                )?;

                match algorithm {
                    LeftJoinAlgorithm::RdfLib { variables } => {
                        let variables = variables.as_ref().map(|variables| {
                            variables
                                .iter()
                                .filter(|name| self.active_graphs.of_variable(name).is_none())
                                .map(|variable| encode_variable(encoded_variables, variable))
                                .collect::<Rc<[_]>>()
                        });
                        let globals = self.encode_bindings(encoded_variables, [])?;
                        Rc::new(move |from| {
                            Box::new(RdfLibLeftJoinIterator {
                                right_evaluator: Rc::clone(&right),
                                expression: Rc::clone(&expression),
                                left_iter: left(from.clone()),
                                current_right: Box::new(empty()),
                                left: None,
                                matched: false,
                                parent: from,
                                globals: globals.clone(),
                                variables: variables.clone(),
                                wanted: wanted.as_ref().and_then(WantedOptional::current),
                            })
                        })
                    }
                    LeftJoinAlgorithm::HashBuildRightProbeLeft { keys } => {
                        // Real hash join
                        let keys = keys
                            .iter()
                            .map(|v| encode_variable(encoded_variables, v))
                            .collect::<Vec<_>>();
                        Rc::new(move |from| {
                            let mut errors = Vec::default();
                            let mut right_values = InternalTupleSet::new(keys.clone());
                            right_values.extend(right(from.clone()).filter_map(
                                |result| match result {
                                    Ok(result) => Some(result),
                                    Err(error) => {
                                        errors.push(Err(error));
                                        None
                                    }
                                },
                            ));
                            if right_values.is_empty() && errors.is_empty() {
                                return left(from);
                            }
                            Box::new(HashLeftJoinIterator {
                                left_iter: left(from),
                                right: right_values,
                                buffered_results: errors,
                                expression: Rc::clone(&expression),
                            })
                        })
                    }
                }
            }
            GraphPattern::RdfLibFilter {
                inner,
                expression,
                variables,
                no_isolated_scope,
            } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;
                let expression = self.effective_boolean_value_expression_evaluator(
                    expression,
                    encoded_variables,
                    stat_children,
                )?;
                let mut retained = variables
                    .iter()
                    .flatten()
                    .filter(|name| self.active_graphs.of_variable(name).is_none())
                    .map(|variable| encode_variable(encoded_variables, variable))
                    .collect::<Vec<_>>();
                retained.sort_unstable();
                let globals = self.encode_bindings(encoded_variables, [])?;
                let no_isolated_scope = *no_isolated_scope;
                Rc::new(move |from| {
                    let expression = Rc::clone(&expression);
                    let retained = retained.clone();
                    let globals = globals.clone();
                    Box::new(child(from.clone()).filter(move |tuple| match tuple {
                        Ok(tuple) => {
                            let mut guard = InternalTuple::with_capacity(tuple.capacity());
                            for (index, value) in tuple.iter().enumerate() {
                                if let Some(value) = value
                                    && (no_isolated_scope
                                        || retained.binary_search(&index).is_ok()
                                        || globals.contains(index)
                                        || !from.contains(index))
                                {
                                    guard.set(index, value);
                                }
                            }
                            for (index, value) in globals.iter().enumerate() {
                                if let Some(value) = value
                                    && !guard.contains(index)
                                {
                                    guard.set(index, value);
                                }
                            }
                            expression(&guard).unwrap_or(false)
                        }
                        Err(_) => true,
                    }))
                })
            }
            GraphPattern::Filter { inner, expression } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;
                let expression = self.over_groups(inner, || {
                    self.effective_boolean_value_expression_evaluator(
                        expression,
                        encoded_variables,
                        stat_children,
                    )
                })?;
                Rc::new(move |from| {
                    let expression = Rc::clone(&expression);
                    Box::new(child(from).filter(move |tuple| match tuple {
                        Ok(tuple) => expression(tuple).unwrap_or(false),
                        Err(_) => true,
                    }))
                })
            }
            GraphPattern::Union { inner } => {
                let children = inner
                    .iter()
                    .map(|child| {
                        let (child, child_stats) =
                            self.graph_pattern_evaluator(child, encoded_variables);
                        stat_children.push(child_stats);
                        child
                    })
                    .collect::<Result<Vec<_>, _>>()?;

                Rc::new(move |from| {
                    Box::new(UnionIterator {
                        plans: children.clone(),
                        input: from,
                        current_iterator: Box::new(empty()),
                        current_plan: 0,
                    })
                })
            }
            GraphPattern::Extend {
                inner,
                variable,
                expression,
            } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;

                let position = encode_variable(encoded_variables, variable);
                if let Some(expression) = self.over_groups(inner, || {
                    self.internal_expression_evaluator(expression, encoded_variables, stat_children)
                })? {
                    return Ok(Rc::new(move |from| {
                        let expression = Rc::clone(&expression);
                        Box::new(child(from).map(move |tuple| {
                            let mut tuple = tuple?;
                            if let Some(value) = expression(&tuple) {
                                tuple.set(position, value);
                            }
                            Ok(tuple)
                        }))
                    }));
                }

                let expression = self.over_groups(inner, || {
                    self.expression_evaluator(expression, encoded_variables, stat_children)
                })?;
                let dataset = self.dataset.clone();
                Rc::new(move |from| {
                    let expression = Rc::clone(&expression);
                    let dataset = dataset.clone();
                    Box::new(child(from).map(move |tuple| {
                        let mut tuple = tuple?;
                        if let Some(value) = expression(&tuple) {
                            tuple.set(position, dataset.internalize_expression_term(value)?);
                        }
                        Ok(tuple)
                    }))
                })
            }
            GraphPattern::OrderBy { inner, expression } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;
                let by = self.over_groups(inner, || {
                    expression
                        .iter()
                        .map(|comp| {
                            Ok(match comp {
                                OrderExpression::Asc(expression) => {
                                    ComparatorFunction::Asc(self.expression_evaluator(
                                        expression,
                                        encoded_variables,
                                        stat_children,
                                    )?)
                                }
                                OrderExpression::Desc(expression) => {
                                    ComparatorFunction::Desc(self.expression_evaluator(
                                        expression,
                                        encoded_variables,
                                        stat_children,
                                    )?)
                                }
                            })
                        })
                        .collect::<Result<Vec<_>, QueryEvaluationError>>()
                })?;
                Rc::new(move |from| {
                    let mut errors = Vec::default();
                    let mut values = child(from)
                        .filter_map(|result| match result {
                            Ok(result) => Some(result),
                            Err(error) => {
                                errors.push(Err(error));
                                None
                            }
                        })
                        .collect::<Vec<_>>();
                    values.sort_unstable_by(|a, b| {
                        for comp in &by {
                            match comp {
                                ComparatorFunction::Asc(expression) => {
                                    match cmp_terms(expression(a).as_ref(), expression(b).as_ref())
                                    {
                                        Ordering::Greater => return Ordering::Greater,
                                        Ordering::Less => return Ordering::Less,
                                        Ordering::Equal => (),
                                    }
                                }
                                ComparatorFunction::Desc(expression) => {
                                    match cmp_terms(expression(a).as_ref(), expression(b).as_ref())
                                    {
                                        Ordering::Greater => return Ordering::Less,
                                        Ordering::Less => return Ordering::Greater,
                                        Ordering::Equal => (),
                                    }
                                }
                            }
                        }
                        Ordering::Equal
                    });
                    Box::new(errors.into_iter().chain(values.into_iter().map(Ok)))
                })
            }
            GraphPattern::Distinct { inner } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;
                Rc::new(move |from| Box::new(hash_deduplicate(child(from))))
            }
            GraphPattern::Reduced { inner } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;
                Rc::new(move |from| {
                    Box::new(ConsecutiveDeduplication {
                        inner: child(from),
                        current: None,
                    })
                })
            }
            GraphPattern::Slice {
                inner,
                start,
                length,
            } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let mut child = child?;
                #[expect(clippy::shadow_same)]
                let start = *start;
                if start > 0 {
                    child = Rc::new(move |from| Box::new(child(from).skip(start)));
                }
                if let Some(length) = *length {
                    child = Rc::new(move |from| Box::new(child(from).take(length)));
                }
                child
            }
            GraphPattern::Project { inner, variables } => {
                let mut inner_encoded_variables = variables.clone();
                for variable in self
                    .initial_bindings
                    .iter()
                    .flat_map(|bindings| bindings.keys())
                {
                    encode_variable(&mut inner_encoded_variables, variable);
                }
                let correlated = self.in_correlated_subquery.replace(
                    self.in_correlated_subquery.get()
                        || !self.has_initial_values()
                            && inner.hides_one_of(variables, encoded_variables),
                );
                // RDFLib's order gives a subquery the whole row, so nothing is missing there.
                let outer_row = self
                    .outer_row
                    .as_ref()
                    .filter(|_| self.initial_bindings.is_none())
                    .map(|row| (row, row.enter_subquery(variables)));
                let (child, child_stats) =
                    self.graph_pattern_evaluator(inner, &mut inner_encoded_variables);
                if let Some((row, around)) = outer_row {
                    row.leave_subquery(around);
                }
                self.in_correlated_subquery.set(correlated);
                stat_children.push(child_stats);
                let child = child?;
                let mapping = variables
                    .iter()
                    .enumerate()
                    .map(|(new_variable, variable)| {
                        (new_variable, encode_variable(encoded_variables, variable))
                    })
                    .collect::<Rc<[(usize, usize)]>>();
                let rdflib = self.initial_bindings.is_some();
                let input_mapping = if rdflib {
                    inner_encoded_variables
                        .iter()
                        .enumerate()
                        .map(|(inner, variable)| {
                            (inner, encode_variable(encoded_variables, variable))
                        })
                        .collect::<Rc<[(usize, usize)]>>()
                } else {
                    mapping.clone()
                };
                Rc::new(move |from| {
                    let mapping = Rc::clone(&mapping);
                    let reusable_prefix = !rdflib
                        && from.inner.is_empty()
                        && mapping.iter().all(|(input, output)| input == output);
                    let mut input_tuple = InternalTuple::with_capacity(input_mapping.len());
                    for (input_key, output_key) in &*input_mapping {
                        if let Some(value) = from.get(*output_key) {
                            input_tuple.set(*input_key, value.clone());
                        }
                    }
                    Box::new(child(input_tuple).filter_map(move |tuple| {
                        match tuple {
                            Ok(mut tuple) => {
                                // The child owns this tuple. A small identity
                                // projection can retire its private suffix in
                                // place rather than allocate and clone a row.
                                // Do not retain wide child buffers downstream.
                                if reusable_prefix && tuple.inner.capacity() <= 4 {
                                    tuple.inner.truncate(mapping.len());
                                    // Match the copied projection's canonical
                                    // domain: trailing unbound slots are absent.
                                    // DISTINCT hashes the internal tuple itself.
                                    while tuple.inner.last().is_some_and(Option::is_none) {
                                        tuple.inner.pop();
                                    }
                                    return Some(Ok(tuple));
                                }
                                let mut output_tuple = if rdflib {
                                    InternalTuple::with_capacity(mapping.len())
                                } else {
                                    from.clone()
                                };
                                for (input_key, output_key) in &*mapping {
                                    if let Some(value) = tuple.get(*input_key) {
                                        if let Some(existing_value) = output_tuple.get(*output_key)
                                        {
                                            if !rdflib && existing_value != value {
                                                return None; // Conflict
                                            }
                                        }
                                        output_tuple.set(*output_key, value.clone());
                                    }
                                }
                                Some(Ok(output_tuple))
                            }
                            Err(e) => Some(Err(e)),
                        }
                    }))
                })
            }
            GraphPattern::Group {
                inner,
                aggregates,
                variables,
            } => {
                let (child, child_stats) = self.graph_pattern_evaluator(inner, encoded_variables);
                stat_children.push(child_stats);
                let child = child?;
                let key_variables = variables
                    .iter()
                    .map(|k| encode_variable(encoded_variables, k))
                    .collect::<Rc<[_]>>();
                let outside = self.in_aggregate.replace(true);
                let accumulator_builders = aggregates
                    .iter()
                    .map(|(_, aggregate)| {
                        self.accumulator_builder(aggregate, encoded_variables, stat_children)
                    })
                    .collect::<Result<Vec<_>, _>>();
                self.in_aggregate.set(outside);
                let accumulator_builders = accumulator_builders?;
                // A key can have its value from the outer row of EXISTS.
                let outer_keys = variables
                    .iter()
                    .map(|key| self.hidden_value(key))
                    .collect::<Rc<[_]>>(); // bounded: the variables of one query.
                let accumulator_variables = aggregates
                    .iter()
                    .map(|(variable, _)| encode_variable(encoded_variables, variable))
                    .collect::<Vec<_>>();
                let dataset = self.dataset.clone();
                let rdflib = self.initial_bindings.is_some();
                Rc::new(move |from| {
                    let tuple_size = from.capacity();
                    // A substituted variable keeps its value after grouping, as after any
                    // other operator. RDFLib's bindings are put back by the projection.
                    //
                    // A projection only lets in the variables that it returns. So without
                    // substitutions one case changes: EXISTS with a subquery whose aggregate
                    // has the name of an outer variable and is used by that name in HAVING.
                    // The group then has the outer value. See TURBO-PATCH.md.
                    let outer = if rdflib {
                        InternalTuple::with_capacity(tuple_size)
                    } else {
                        from.clone()
                    };
                    let key_variables = Rc::clone(&key_variables);
                    let outer_keys = Rc::clone(&outer_keys);
                    let mut errors = Vec::default();
                    let mut accumulators_for_group = FxHashMap::<
                        Vec<Option<D::InternalTerm>>,
                        Vec<AccumulatorWrapper<'_, D::InternalTerm>>,
                    >::default();
                    if key_variables.is_empty() {
                        // There is always a single group if there is no GROUP BY
                        accumulators_for_group.insert(
                            Vec::new(),
                            accumulator_builders.iter().map(|c| c()).collect::<Vec<_>>(),
                        );
                    }
                    child(from)
                        .filter_map(|result| match result {
                            Ok(result) => Some(result),
                            Err(error) => {
                                errors.push(error);
                                None
                            }
                        })
                        .for_each(|tuple| {
                            // TODO avoid copy for key?
                            let key = key_variables
                                .iter()
                                .zip(&*outer_keys)
                                .map(|(v, outer)| {
                                    tuple.get(*v).cloned().or_else(|| outer.as_ref()?.value(0))
                                })
                                .collect();

                            let key_accumulators =
                                accumulators_for_group.entry(key).or_insert_with(|| {
                                    accumulator_builders.iter().map(|c| c()).collect::<Vec<_>>()
                                });
                            for accumulator in key_accumulators {
                                accumulator.accumulate(&tuple);
                            }
                        });
                    let accumulator_variables = accumulator_variables.clone();
                    let dataset = dataset.clone();
                    Box::new(
                        errors
                            .into_iter()
                            .map(Err)
                            .chain(accumulators_for_group.into_iter().map(
                                move |(key, accumulators)| {
                                    let mut result = outer.clone();
                                    for (variable, value) in key_variables.iter().zip(key) {
                                        if let Some(value) = value {
                                            result.set(*variable, value);
                                        }
                                    }
                                    for (accumulator, variable) in
                                        accumulators.into_iter().zip(&accumulator_variables)
                                    {
                                        if let Some(value) = accumulator.finish() {
                                            result.set(
                                                *variable,
                                                match value {
                                                    Accumulated::Internal(value) => value,
                                                    Accumulated::Value(value) => dataset
                                                        .internalize_expression_term(value)?,
                                                },
                                            );
                                        }
                                    }
                                    Ok(result)
                                },
                            )),
                    )
                })
            }
            GraphPattern::Service {
                name,
                inner,
                silent,
            } => {
                #[expect(clippy::shadow_same)]
                let silent = *silent;
                let service_name =
                    TupleSelector::from_named_node_pattern(name, encoded_variables, &self.dataset)?;
                inner.lookup_used_variables(&mut |v| {
                    encode_variable(encoded_variables, v);
                }); // We fill "encoded_variables"
                let graph_pattern = spargebra::algebra::GraphPattern::from(inner.as_ref());
                let variables = Rc::from(encoded_variables.as_slice());
                let eval = self.clone();
                Rc::new(move |from| {
                    match eval.evaluate_service(
                        &service_name,
                        &graph_pattern,
                        Rc::clone(&variables),
                        &from,
                    ) {
                        Ok(result) => Box::new(result.filter_map(move |binding| {
                            binding
                                .map(|binding| binding.combine_with(&from))
                                .transpose()
                        })),
                        Err(e) => {
                            if silent {
                                Box::new(once(Ok(from)))
                            } else {
                                Box::new(once(Err(e)))
                            }
                        }
                    }
                })
            }
        })
    }
    // These are not part of the function above, because that calls itself for every level of a
    // query and so has to use little of the stack.
    #[inline(never)]
    fn lazy_join(
        &self,
        (left, right): (
            InternalTupleEvaluator<'a, D::InternalTerm>,
            InternalTupleEvaluator<'a, D::InternalTerm>,
        ),
        join: &LazyJoin,
        wanted: Option<Rc<Wanted<D::InternalTerm>>>,
        encoded_variables: &mut Vec<Variable>,
    ) -> Result<InternalTupleEvaluator<'a, D::InternalTerm>, QueryEvaluationError> {
        let compared = join
            .compared_variables
            .iter()
            .map(|variable| encode_variable(encoded_variables, variable))
            .collect::<Rc<[_]>>(); // bounded: the variables of one query.
        let globals = Rc::new(self.encode_bindings(encoded_variables, [])?);
        let are_initial = |variables: &[Variable]| {
            variables.iter().all(|variable| {
                self.initial_bindings
                    .as_ref()
                    .is_some_and(|initial| initial.contains_key(variable))
            })
        };
        let compares_globals = self.is_update && are_initial(&join.optional_variables);
        // The values of the right side are only certain to be those of SPARQL if it
        // uses no variable that has a value because of the left row alone.
        // SPARQL has no initial values. Both sides of MINUS share them in RDFLib,
        // whose queries do not compare, so there we do not either.
        let compares = !self.in_given_minus.get()
            && join
                .unsafe_variables
                .as_ref()
                .is_some_and(|variables| are_initial(variables));
        let alone = if compares && !join.has_optional_values {
            None
        } else {
            self.group_alone(&right, join, wanted, &globals, encoded_variables)
        }
        .map(Rc::new);
        Ok(Rc::new(move |from| {
            let right = Rc::clone(&right);
            let alone = alone.clone();
            let globals = Rc::clone(&globals);
            let compared = Rc::clone(&compared);
            Box::new(left(from).flat_map(
                move |row| -> InternalTuplesIterator<'a, D::InternalTerm> {
                    match row {
                        Ok(left) => {
                            let mut context = left.clone();
                            context.overwrite_from(&globals);
                            if alone.as_ref().is_some_and(|group| !group.fits(&context)) {
                                return Box::new(empty());
                            }
                            let globals = Rc::clone(&globals);
                            let compared = Rc::clone(&compared);
                            Box::new(right(context).filter_map(move |row| {
                                row.map(|mut row| {
                                    if compares {
                                        // BIND and a subquery can give another value
                                        // than the left row has.
                                        row.join_with_left(
                                            &left,
                                            &compared,
                                            &globals,
                                            compares_globals,
                                        )
                                    } else {
                                        row.overwrite_from(&left);
                                        Some(row)
                                    }
                                })
                                .transpose()
                            }))
                        }
                        Err(error) => Box::new(once(Err(error))),
                    }
                },
            ))
        }))
    }

    #[inline(never)]
    fn minus(
        &self,
        pattern: &GraphPattern,
        left: &GraphPattern,
        right: &GraphPattern,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<InternalTupleEvaluator<'a, D::InternalTerm>, QueryEvaluationError> {
        // A subquery that sees outer values has other rows on the left than SPARQL. Rows
        // of SPARQL on the right would remove too many of them, so there nothing changes.
        let given = self.has_initial_values() || self.in_correlated_subquery.get();
        self.used_names.take();
        let (left_evaluator, left_stats) = self.graph_pattern_evaluator(left, encoded_variables);
        stat_children.push(left_stats);
        let left_names = UsedNames::take(&self.used_names, left);
        let outside = self
            .in_given_minus
            .replace(self.in_given_minus.get() || given);
        let in_minus = self.in_minus.replace(true);
        let (right_evaluator, right_stats) = self.graph_pattern_evaluator(right, encoded_variables);
        self.in_given_minus.set(outside);
        self.in_minus.set(in_minus);
        stat_children.push(right_stats);
        let sides = (left_evaluator?, right_evaluator?);
        Ok(self.minus_rows(pattern, sides, left_names, given, encoded_variables))
    }

    /// Leaves out the rows of the left side that a row of the right side fits.
    #[inline(never)]
    fn minus_rows(
        &self,
        pattern: &GraphPattern,
        (left, right): (
            InternalTupleEvaluator<'a, D::InternalTerm>,
            InternalTupleEvaluator<'a, D::InternalTerm>,
        ),
        left_names: Option<UsedNames>,
        given: bool,
        encoded_variables: &mut Vec<Variable>,
    ) -> InternalTupleEvaluator<'a, D::InternalTerm> {
        let GraphPattern::Minus {
            left: left_pattern,
            right: right_pattern,
            algorithm: MinusAlgorithm::HashBuildRightProbeLeft { keys },
            unshared,
        } = pattern
        else {
            unreachable!("only called for MINUS")
        };
        let mut column = |name: &Variable| encode_variable(encoded_variables, name);
        let right_names = UsedNames::take(&self.used_names, right_pattern);
        // The columns that both sides use, if MINUS only looks at those. Then the right side does
        // not see the outer row.
        let shared = (!given && (right_names.is_some() || right_pattern.ignores_outer_values()))
            .then(|| {
                let left = left_names.unwrap_or_else(|| UsedNames::of(left_pattern, &mut column));
                let right =
                    right_names.unwrap_or_else(|| UsedNames::of(right_pattern, &mut column));
                let shared = left.shared_with(&right).collect::<Rc<[_]>>(); // bounded: the variables of one query.
                self.used_names.set(Some(left.with(right, pattern)));
                shared
            });
        let unshared = unshared.iter().map(&mut column).collect::<Rc<[_]>>();
        let keys = keys.iter().map(&mut column).collect::<Vec<_>>();
        // EXISTS puts the values of its row into the pattern, so there they stay.
        let sees_outside = shared.is_none() || self.outer_row.is_some();
        // Without the outer row, the right side has the same rows for every outer row. Inside a
        // `GRAPH ?g` that is only so while the group is evaluated for the same graph.
        let graph = self.active_graphs.innermost();
        let remembered = RefCell::new(None);
        Rc::new(move |from| {
            let build = |start| {
                let mut rows = InternalTupleSet::new(keys.clone());
                rows.extend(right(start).filter_map(Result::ok));
                Rc::new(rows)
            };
            let right_values = if sees_outside {
                build(from.clone())
            } else {
                let graph = graph.as_ref().and_then(ActiveGraph::get);
                let known = remembered
                    .borrow()
                    .as_ref()
                    .filter(|(of, _)| *of == graph)
                    .map(|(_, rows)| Rc::clone(rows));
                known.unwrap_or_else(|| {
                    let rows = build(InternalTuple::with_capacity(from.capacity()));
                    *remembered.borrow_mut() = Some((graph, Rc::clone(&rows)));
                    rows
                })
            };
            if right_values.is_empty() {
                return left(from);
            }
            let (unshared, shared) = (Rc::clone(&unshared), shared.clone());
            Box::new(left(from).filter(move |left_tuple| {
                if let Ok(left_tuple) = left_tuple {
                    !right_values.get(left_tuple).iter().any(|right_tuple| {
                        are_compatible_and_not_disjointed(
                            left_tuple,
                            right_tuple,
                            &unshared,
                            shared.as_deref(),
                        )
                    })
                } else {
                    true
                }
            }))
        })
    }

    fn evaluate_service(
        &self,
        service_name: &TupleSelector<D::InternalTerm>,
        graph_pattern: &spargebra::algebra::GraphPattern,
        variables: Rc<[Variable]>,
        from: &InternalTuple<D::InternalTerm>,
    ) -> Result<InternalTuplesIterator<'a, D::InternalTerm>, QueryEvaluationError> {
        let service_name = service_name
            .get_pattern_value(
                from,
                #[cfg(feature = "sparql-12")]
                &self.dataset,
            )?
            .ok_or(QueryEvaluationError::UnboundService)?;
        let service_name = match self.dataset.externalize_term(service_name)? {
            Term::NamedNode(service_name) => service_name,
            term => return Err(QueryEvaluationError::InvalidServiceName(term)),
        };
        let iter =
            self.service_handler
                .handle(&service_name, graph_pattern, self.base_iri.as_deref())?;
        Ok(encode_bindings(self.dataset.clone(), variables, iter))
    }

    fn accumulator_builder(
        &self,
        expression: &AggregateExpression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<Box<dyn Fn() -> AccumulatorWrapper<'a, D::InternalTerm> + 'a>, QueryEvaluationError>
    {
        Ok(match expression {
            AggregateExpression::CountSolutions { distinct } => {
                if *distinct {
                    Box::new(move || AccumulatorWrapper::CountDistinctTuple {
                        count: 0,
                        seen: FxHashSet::default(),
                    })
                } else {
                    Box::new(move || AccumulatorWrapper::CountTuple { count: 0 })
                }
            }
            AggregateExpression::FunctionCall {
                name,
                distinct,
                expr,
            } => match name {
                AggregateFunction::Count => {
                    if let Some(evaluator) =
                        self.internal_expression_evaluator(expr, encoded_variables, stat_children)?
                    {
                        return Ok(if *distinct {
                            Box::new(move || AccumulatorWrapper::CountDistinctInternal {
                                evaluator: Rc::clone(&evaluator),
                                seen: FxHashSet::default(),
                                count: 0,
                            })
                        } else {
                            Box::new(move || AccumulatorWrapper::CountInternal {
                                evaluator: Rc::clone(&evaluator),
                                count: 0,
                            })
                        });
                    }
                    if *distinct {
                        let evaluator =
                            self.kept_term_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::DistinctExpression {
                            evaluator: evaluator.clone(),
                            lacks_value: None,
                            seen: Box::default(),
                            accumulator: Some(Box::new(CountAccumulator::default())),
                        })
                    } else {
                        let evaluator =
                            self.expression_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::Expression {
                            evaluator: Rc::clone(&evaluator),
                            lacks_value: None,
                            accumulator: Some(Box::new(CountAccumulator::default())),
                        })
                    }
                }
                AggregateFunction::Sum => {
                    let lacks_value = self.lacks_value(expr, encoded_variables);
                    if *distinct {
                        let evaluator =
                            self.kept_term_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::DistinctExpression {
                            evaluator: evaluator.clone(),
                            lacks_value: Some(Rc::clone(&lacks_value)),
                            seen: Box::default(),
                            accumulator: Some(Box::new(SumAccumulator::default())),
                        })
                    } else {
                        let evaluator =
                            self.expression_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::Expression {
                            evaluator: Rc::clone(&evaluator),
                            lacks_value: Some(Rc::clone(&lacks_value)),
                            accumulator: Some(Box::new(SumAccumulator::default())),
                        })
                    }
                }
                // DISTINCT does not change the smallest or the largest value.
                AggregateFunction::Min | AggregateFunction::Max => {
                    let evaluator =
                        self.kept_term_evaluator(expr, encoded_variables, stat_children)?;
                    let replace = if *name == AggregateFunction::Min {
                        Ordering::Less
                    } else {
                        Ordering::Greater
                    };
                    // RDFLib gives no value if an expression such as ?x + 1 lacks one.
                    let lacks_value = matches!(expr, Expression::Variable(_))
                        .then(|| self.lacks_value(expr, encoded_variables));
                    Box::new(move || AccumulatorWrapper::Extreme {
                        evaluator: evaluator.clone(),
                        lacks_value: lacks_value.clone(),
                        replace,
                        value: Ok(None),
                    })
                }
                AggregateFunction::Avg => {
                    let lacks_value = self.lacks_value(expr, encoded_variables);
                    if *distinct {
                        let evaluator =
                            self.kept_term_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::DistinctExpression {
                            evaluator: evaluator.clone(),
                            lacks_value: Some(Rc::clone(&lacks_value)),
                            seen: Box::default(),
                            accumulator: Some(Box::new(AvgAccumulator::default())),
                        })
                    } else {
                        let evaluator =
                            self.expression_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::Expression {
                            evaluator: Rc::clone(&evaluator),
                            lacks_value: Some(Rc::clone(&lacks_value)),
                            accumulator: Some(Box::new(AvgAccumulator::default())),
                        })
                    }
                }
                AggregateFunction::Sample => {
                    let evaluator =
                        self.kept_term_evaluator(expr, encoded_variables, stat_children)?;
                    Box::new(move || AccumulatorWrapper::Sample {
                        evaluator: evaluator.clone(),
                        value: None,
                    })
                }
                AggregateFunction::GroupConcat { separator } => {
                    let separator: Rc<str> = Rc::from(separator.as_deref().unwrap_or(" "));
                    let distinct = *distinct;
                    let evaluator =
                        self.text_evaluator(expr, distinct, encoded_variables, stat_children)?;
                    let lacks_value = self.lacks_value(expr, encoded_variables);
                    Box::new(move || AccumulatorWrapper::GroupConcat {
                        evaluator: evaluator.clone(),
                        seen: Box::default(),
                        lacks_value: Rc::clone(&lacks_value),
                        separator: Rc::clone(&separator),
                        text: Ok(None),
                    })
                }
                AggregateFunction::Custom(function_name) => {
                    let Some(function) = self.custom_aggregate_functions.get(function_name) else {
                        return Err(QueryEvaluationError::UnsupportedCustomFunction(
                            function_name.clone(),
                        ));
                    };
                    let function = Arc::clone(function);
                    if *distinct {
                        let evaluator =
                            self.kept_term_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::DistinctExpression {
                            evaluator: evaluator.clone(),
                            lacks_value: None,
                            seen: Box::default(),
                            accumulator: Some(Box::new(CustomAccumulator(function()))),
                        })
                    } else {
                        let evaluator =
                            self.expression_evaluator(expr, encoded_variables, stat_children)?;
                        Box::new(move || AccumulatorWrapper::Expression {
                            evaluator: Rc::clone(&evaluator),
                            lacks_value: None,
                            accumulator: Some(Box::new(CustomAccumulator(function()))),
                        })
                    }
                }
            },
        })
    }

    /// Evaluates an expression and returns an internal term
    ///
    /// Returns None if building such expression would mean to convert back to an internal term at the end.
    #[expect(clippy::type_complexity)]
    fn internal_expression_evaluator(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<
        Option<Rc<dyn Fn(&InternalTuple<D::InternalTerm>) -> Option<D::InternalTerm> + 'a>>,
        QueryEvaluationError,
    > {
        Ok(try_build_internal_expression_evaluator(
            expression,
            &mut ExpressionContext {
                evaluator: self,
                encoded_variables,
                stat_children,
            },
        )?)
    }

    /// The internal term of an expression that can return a term which its value doesn't keep.
    /// None for any other expression: its value says everything, and costs less.
    #[expect(clippy::type_complexity)]
    fn exact_term_evaluator(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<
        Option<Rc<dyn Fn(&InternalTuple<D::InternalTerm>) -> Option<D::InternalTerm> + 'a>>,
        QueryEvaluationError,
    > {
        let context = &mut ExpressionContext {
            evaluator: self,
            encoded_variables,
            stat_children,
        };
        let is_exact = can_return_exact_term(expression, &mut |name| {
            context.custom_function(name).is_some()
        });
        Ok(if is_exact {
            try_build_internal_expression_evaluator(expression, context)?
        } else {
            None
        })
    }

    /// Has one of the variables of the expression no value in a solution? RDFLib leaves
    /// such solutions out of an aggregate. Other expression errors stay errors.
    fn lacks_value(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
    ) -> LacksValue<'a, D::InternalTerm> {
        let variables = expression
            .used_variables()
            .into_iter()
            .filter(|variable| {
                self.initial_bindings
                    .as_ref()
                    .is_none_or(|bindings| !bindings.contains_key(*variable))
            })
            .map(|variable| {
                let hidden = self.hidden_value(variable);
                (encode_variable(encoded_variables, variable), hidden)
            })
            .collect::<Vec<_>>();
        Rc::new(move |tuple| {
            variables.iter().any(|(variable, hidden)| {
                !tuple.contains(*variable)
                    && hidden.as_ref().is_none_or(|outer| outer.value(0).is_none())
            })
        })
    }

    /// The text of `xsd:string(...)`, or None for another expression.
    #[expect(clippy::type_complexity)]
    fn string_cast_evaluator(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<
        Option<ExpressionEvaluator<'a, InternalTuple<D::InternalTerm>, String>>,
        QueryEvaluationError,
    > {
        #[cfg(feature = "exact-custom-function-terms")]
        return Ok(try_build_string_cast(
            expression,
            &mut ExpressionContext {
                evaluator: self,
                encoded_variables,
                stat_children,
            },
        )?);
        #[cfg(not(feature = "exact-custom-function-terms"))]
        {
            let _ = (expression, encoded_variables, stat_children);
            Ok(None)
        }
    }

    /// The text of each value as it is in the data.
    fn text_evaluator(
        &self,
        expression: &Expression,
        distinct: bool,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<TextEvaluator<'a, D::InternalTerm>, QueryEvaluationError> {
        let cast = self.string_cast_evaluator(expression, encoded_variables, stat_children)?;
        if cast.is_none()
            && let Some(evaluator) =
                self.exact_term_evaluator(expression, encoded_variables, stat_children)?
        {
            let dataset = self.dataset.clone();
            let text = move |term| {
                Some(term_constructors::text(
                    dataset.externalize_term(term).ok()?,
                ))
            };
            return Ok(if distinct {
                TextEvaluator::Distinct(Rc::new(move |tuple, seen| {
                    let term = evaluator(tuple)?;
                    Some(if seen.insert(term.clone()) {
                        Some(text(term)?)
                    } else {
                        None
                    })
                }))
            } else {
                TextEvaluator::All(Rc::new(move |tuple| text(evaluator(tuple)?)))
            });
        }
        let evaluator: ExpressionEvaluator<'a, InternalTuple<D::InternalTerm>, ExpressionTerm> =
            if let Some(cast) = cast {
                Rc::new(move |tuple| Some(ExpressionTerm::StringLiteral(cast(tuple)?)))
            } else {
                self.expression_evaluator(expression, encoded_variables, stat_children)?
            };
        let text = |value| match value {
            ExpressionTerm::StringLiteral(text) => text,
            value => term_constructors::text(value.into()),
        };
        Ok(if distinct {
            TextEvaluator::Distinct(Rc::new(move |tuple, seen| {
                let value = evaluator(tuple)?;
                Some(seen.insert_value(&value).then(|| text(value)))
            }))
        } else {
            TextEvaluator::All(Rc::new(move |tuple| Some(text(evaluator(tuple)?))))
        })
    }

    /// Evaluate an expression for its value, together with the exact term if the value
    /// doesn't keep it
    fn kept_term_evaluator(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<KeptTermEvaluator<'a, D::InternalTerm>, QueryEvaluationError> {
        if let Some(cast) =
            self.string_cast_evaluator(expression, encoded_variables, stat_children)?
        {
            return Ok(KeptTermEvaluator::TypedString(cast));
        }
        let Some(term) = self.exact_term_evaluator(expression, encoded_variables, stat_children)?
        else {
            return Ok(KeptTermEvaluator::Value(self.expression_evaluator(
                expression,
                encoded_variables,
                stat_children,
            )?));
        };
        if matches!(expression, Expression::Variable(_)) {
            let value = self.expression_evaluator(expression, encoded_variables, stat_children)?;
            return Ok(KeptTermEvaluator::Variable { term, value });
        }
        let dataset = self.dataset.clone();
        Ok(KeptTermEvaluator::Term {
            term,
            value_of: Rc::new(move |term| dataset.externalize_expression_term(term).ok()),
        })
    }

    /// Evaluate an expression and return its effective boolean value
    pub(crate) fn effective_boolean_value_expression_evaluator(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<ExpressionEvaluator<'a, InternalTuple<D::InternalTerm>, bool>, QueryEvaluationError>
    {
        // TODO: avoid dyn?
        if let Some(eval) =
            self.internal_expression_evaluator(expression, encoded_variables, stat_children)?
        {
            let dataset = self.dataset.clone();
            return Ok(Rc::new(move |tuple| {
                dataset
                    .internal_term_effective_boolean_value(eval(tuple)?)
                    .ok()?
            }));
        }
        let eval = self.expression_evaluator(expression, encoded_variables, stat_children)?;
        Ok(Rc::new(move |tuple| eval(tuple)?.effective_boolean_value()))
    }

    /// Evaluate an expression and return an explicit ExpressionTerm
    pub(crate) fn expression_evaluator(
        &self,
        expression: &Expression,
        encoded_variables: &mut Vec<Variable>,
        stat_children: &mut Vec<Rc<EvalNodeWithStats>>,
    ) -> Result<
        ExpressionEvaluator<'a, InternalTuple<D::InternalTerm>, ExpressionTerm>,
        QueryEvaluationError,
    > {
        Ok(build_expression_evaluator(
            expression,
            &mut ExpressionContext {
                evaluator: self,
                encoded_variables,
                stat_children,
            },
        )?)
    }

    fn encode_term(&self, term: impl Into<Term>) -> Result<D::InternalTerm, QueryEvaluationError> {
        self.dataset.internalize_term(term.into())
    }

    #[cfg(feature = "sparql-12")]
    fn encode_triple(
        &self,
        triple: &GroundTriple,
    ) -> Result<D::InternalTerm, QueryEvaluationError> {
        self.dataset.internalize_expression_term(
            ExpressionTriple::from(Triple::from(triple.clone())).into(),
        )
    }

    fn encode_property_path(
        &self,
        path: &PropertyPathExpression,
    ) -> Result<Rc<PropertyPath<D::InternalTerm>>, QueryEvaluationError> {
        Ok(Rc::new(match path {
            PropertyPathExpression::NamedNode(node) => {
                PropertyPath::Path(self.encode_term(node.clone())?)
            }
            PropertyPathExpression::Reverse(p) => {
                PropertyPath::Reverse(self.encode_property_path(p)?)
            }
            PropertyPathExpression::Sequence(a, b) => {
                PropertyPath::Sequence(self.encode_property_path(a)?, self.encode_property_path(b)?)
            }
            PropertyPathExpression::Alternative(a, b) => PropertyPath::Alternative(
                self.encode_property_path(a)?,
                self.encode_property_path(b)?,
            ),
            PropertyPathExpression::ZeroOrMore(p) => {
                PropertyPath::ZeroOrMore(self.encode_property_path(p)?)
            }
            PropertyPathExpression::OneOrMore(p) => {
                PropertyPath::OneOrMore(self.encode_property_path(p)?)
            }
            PropertyPathExpression::ZeroOrOne(p) => {
                PropertyPath::ZeroOrOne(self.encode_property_path(p)?)
            }
            PropertyPathExpression::NegatedPropertySet(ps) => PropertyPath::NegatedPropertySet(
                ps.iter()
                    .map(|p| self.encode_term(p.clone()))
                    .collect::<Result<Rc<[_]>, _>>()?,
            ),
        }))
    }
}

impl<'a, D: QueryableDataset<'a>> Clone for SimpleEvaluator<'a, D> {
    fn clone(&self) -> Self {
        Self {
            dataset: self.dataset.clone(),
            base_iri: self.base_iri.clone(),
            now: Rc::clone(&self.now),
            service_handler: Rc::clone(&self.service_handler),
            custom_functions: Rc::clone(&self.custom_functions),
            custom_aggregate_functions: Rc::clone(&self.custom_aggregate_functions),
            run_stats: self.run_stats,
            initial_bindings: self.initial_bindings.clone(),
            substitutions: Rc::clone(&self.substitutions),
            outer_row: self.outer_row.clone(),
            rdflib_exists_conditions: self.rdflib_exists_conditions,
            in_aggregate: self.in_aggregate.clone(),
            explain: self.explain,
            is_update: self.is_update,
            in_given_minus: self.in_given_minus.clone(),
            in_minus: self.in_minus.clone(),
            in_correlated_subquery: self.in_correlated_subquery.clone(),
            used_names: Cell::new(None),
            active_graphs: self.active_graphs.clone(),
            wanted: WantedCell::default(),
        }
    }
}

struct ExpressionContext<'a, E> {
    evaluator: &'a E,
    encoded_variables: &'a mut Vec<Variable>,
    stat_children: &'a mut Vec<Rc<EvalNodeWithStats>>,
}

impl<'a, D: QueryableDataset<'a>> ExpressionEvaluatorContext<'a>
    for ExpressionContext<'_, SimpleEvaluator<'a, D>>
{
    type Tuple = InternalTuple<D::InternalTerm>;
    type Term = D::InternalTerm;
    type Error = QueryEvaluationError;

    fn build_variable_lookup(
        &mut self,
        variable: &Variable,
    ) -> impl Fn(&InternalTuple<D::InternalTerm>) -> Option<D::InternalTerm> + 'a {
        let hidden = self.evaluator.hidden_value(variable);
        let rdflib = self.evaluator.rdflib_exists_conditions;
        let in_aggregate = self.evaluator.in_aggregate.get();
        let variable = encode_variable(self.encoded_variables, variable);
        move |tuple| {
            if rdflib && let Some(value) = hidden.as_ref().and_then(|outer| outer.value(0)) {
                return in_aggregate.then_some(value);
            }
            tuple
                .get(variable)
                .cloned()
                .or_else(|| hidden.as_ref()?.value(0))
        }
    }

    fn build_is_variable_bound(
        &mut self,
        variable: &Variable,
    ) -> impl Fn(&InternalTuple<D::InternalTerm>) -> bool + 'a {
        let hidden = self.evaluator.hidden_value(variable);
        let sees_hidden =
            !self.evaluator.rdflib_exists_conditions || self.evaluator.in_aggregate.get();
        let variable = encode_variable(self.encoded_variables, variable);
        move |tuple| {
            if hidden
                .as_ref()
                .is_some_and(|outer| outer.value(0).is_some())
            {
                return sees_hidden;
            }
            tuple.contains(variable)
        }
    }

    fn build_exists(
        &mut self,
        plan: &GraphPattern,
    ) -> Result<impl Fn(&InternalTuple<D::InternalTerm>) -> bool + 'a, QueryEvaluationError> {
        let rdflib = self.evaluator.rdflib_exists_conditions;
        let around = self.evaluator.outer_row.as_ref();
        let outer_row = OuterRow::inside(around.filter(|_| !rdflib));
        let evaluator = SimpleEvaluator {
            outer_row: Some(outer_row.clone()),
            in_aggregate: Cell::default(),
            ..self.evaluator.clone()
        };
        let (eval, stats) = evaluator.graph_pattern_evaluator(plan, self.encoded_variables);
        self.stat_children.push(stats);
        let eval = eval?;
        let positions = outer_row
            .variables()
            .iter()
            .map(|variable| {
                let hidden = self.evaluator.hidden_value(variable).filter(|_| !rdflib);
                (encode_variable(self.encoded_variables, variable), hidden)
            })
            .collect::<Vec<_>>();
        let globals = self.evaluator.encode_bindings(self.encoded_variables, [])?;
        // An EXISTS is a condition, so for RDFLib's answer it does not see them.
        let removed = self
            .encoded_variables
            .iter()
            .enumerate()
            .filter(|_| rdflib)
            .filter_map(|(position, name)| Some((position, self.evaluator.hidden_value(name)?)))
            .collect::<Vec<_>>(); // bounded: the variables of one query.
        // RDFLib takes the outer values out of the row of the condition, and then evaluates the
        // EXISTS for `bindings or self.bindings`: if nothing is left, for the whole outer row. A
        // value that is given from the start is always left.
        let whole_row = around
            .filter(|_| !removed.is_empty() && self.evaluator.substitutions.is_empty())
            .map(|row| row.values_of(self.encoded_variables.iter()));
        Ok(move |tuple: &InternalTuple<D::InternalTerm>| {
            let mut context = tuple.clone();
            if let Some(outer) = whole_row.as_ref().filter(|outer| outer.cover(tuple)) {
                for position in 0..outer.len() {
                    if let Some(value) = outer.value(position) {
                        context.set(position, value);
                    }
                }
            } else {
                for (position, outer) in &removed {
                    if outer.value(0).is_some() {
                        context.remove(*position);
                    }
                }
            }
            context.overwrite_from(&globals);
            outer_row.enter(positions.iter().map(|(position, hidden)| {
                context
                    .get(*position)
                    .cloned()
                    .or_else(|| hidden.as_ref()?.value(0))
            }));
            eval(context).next().is_some()
        })
    }

    fn internalize_named_node(
        &mut self,
        term: &NamedNode,
    ) -> Result<Self::Term, QueryEvaluationError> {
        self.evaluator.encode_term(term.clone())
    }

    fn internalize_literal(&mut self, term: &Literal) -> Result<Self::Term, QueryEvaluationError> {
        self.evaluator.encode_term(term.clone())
    }

    fn build_internalize_expression_term(
        &mut self,
    ) -> impl Fn(ExpressionTerm) -> Option<Self::Term> + 'a {
        let dataset = self.evaluator.dataset.clone();
        move |t| dataset.internalize_expression_term(t).ok()
    }

    fn build_externalize_expression_term(
        &mut self,
    ) -> impl Fn(Self::Term) -> Option<ExpressionTerm> + 'a {
        let dataset = self.evaluator.dataset.clone();
        move |t| dataset.externalize_expression_term(t).ok()
    }

    #[cfg(feature = "exact-custom-function-terms")]
    fn build_internalize_term(&mut self) -> impl Fn(Term) -> Option<Self::Term> + 'a {
        let dataset = self.evaluator.dataset.clone();
        move |t| dataset.internalize_term(t).ok()
    }

    #[cfg(feature = "exact-custom-function-terms")]
    fn build_externalize_term(&mut self) -> impl Fn(Self::Term) -> Option<Term> + 'a {
        let dataset = self.evaluator.dataset.clone();
        move |t| dataset.externalize_term(t).ok()
    }

    fn now(&mut self) -> DateTime {
        *self.evaluator.now.get_or_init(DateTime::now)
    }

    fn base_iri(&mut self) -> Option<Arc<Iri<String>>> {
        self.evaluator.base_iri.as_ref().map(Arc::clone)
    }

    fn custom_functions(&mut self) -> &CustomFunctionRegistry {
        &self.evaluator.custom_functions
    }

    fn custom_function(
        &mut self,
        name: &NamedNode,
    ) -> Option<crate::dataset::ScopedCustomFunction<'a>> {
        if let Some(function) = self.evaluator.custom_functions.get(name).cloned() {
            return Some(Rc::new(move |args: &[Term]| function(args)));
        }
        self.evaluator.dataset.dataset.scoped_custom_function(name)
    }
}

fn select_projection(pattern: &GraphPattern) -> &[Variable] {
    match pattern {
        GraphPattern::Project { variables, .. } => variables,
        GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Slice { inner, .. } => select_projection(inner),
        _ => panic!("SELECT and DESCRIBE algebra must retain their output projection"),
    }
}

fn project_tuples<'a, T: Clone + 'a>(
    tuples: InternalTuplesIterator<'a, T>,
    positions: Vec<usize>,
) -> InternalTuplesIterator<'a, T> {
    Box::new(tuples.map(move |tuple| {
        let tuple = tuple?;
        let mut output = InternalTuple::with_capacity(positions.len());
        for (destination, source) in positions.iter().enumerate() {
            if let Some(value) = tuple.get(*source) {
                output.set(destination, value.clone());
            }
        }
        Ok(output)
    }))
}

fn decode_bindings<'a, D: QueryableDataset<'a>>(
    dataset: EvalDataset<'a, D>,
    iter: InternalTuplesIterator<'a, D::InternalTerm>,
    variables: Arc<[Variable]>,
) -> QuerySolutionIter<'a> {
    let tuple_size = variables.len();
    QuerySolutionIter::from_tuples(
        variables,
        Box::new(iter.map(move |values| {
            let mut result = vec![None; tuple_size];
            for (i, value) in values?.iter().enumerate() {
                if let Some(term) = value {
                    result[i] = Some(dataset.externalize_term(term)?)
                }
            }
            Ok(result)
        })),
    )
}

// this is used to encode results from a BindingIterator into an InternalTuplesIterator. This happens when SERVICE clauses are evaluated
fn encode_bindings<'a, D: QueryableDataset<'a>>(
    dataset: EvalDataset<'a, D>,
    variables: Rc<[Variable]>,
    iter: QuerySolutionIter<'a>,
) -> InternalTuplesIterator<'a, D::InternalTerm> {
    Box::new(iter.map(move |solution| {
        let mut encoded_terms = InternalTuple::with_capacity(variables.len());
        for (variable, term) in &solution? {
            put_variable_value(
                variable,
                &variables,
                dataset.internalize_term(term.clone())?,
                &mut encoded_terms,
            );
        }
        Ok(encoded_terms)
    }))
}

fn encode_initial_bindings<'a, D: QueryableDataset<'a>>(
    dataset: &EvalDataset<'a, D>,
    variables: &[Variable],
    values: impl IntoIterator<Item = (Variable, Term)>,
) -> Result<InternalTuple<D::InternalTerm>, QueryEvaluationError> {
    let mut encoded_terms = InternalTuple::with_capacity(variables.len());
    for (variable, term) in values {
        if !put_variable_value(
            &variable,
            variables,
            dataset.internalize_term(term)?,
            &mut encoded_terms,
        ) {
            return Err(QueryEvaluationError::NotExistingSubstitutedVariable(
                variable,
            ));
        }
    }
    Ok(encoded_terms)
}

fn put_variable_value<T: Clone>(
    selector: &Variable,
    variables: &[Variable],
    value: T,
    tuple: &mut InternalTuple<T>,
) -> bool {
    for (i, v) in variables.iter().enumerate() {
        if selector == v {
            tuple.set(i, value);
            return true;
        }
    }
    false
}

/// A value with the term it came from, so that MIN, MAX and SAMPLE return that very term.
struct KeptTerm<T> {
    exact: ExactTerm<T>,
    value: ExpressionTerm,
}

enum ExactTerm<T> {
    /// The value says everything.
    SameAsValue,
    Internal(T),
    /// The text of the value with the datatype xsd:string, which the value doesn't keep.
    TypedString,
}

enum Accumulated<T> {
    Internal(T),
    Value(ExpressionTerm),
}

impl<T> KeptTerm<T> {
    fn into_term(self) -> Accumulated<T> {
        Accumulated::Value(match (self.exact, self.value) {
            (ExactTerm::Internal(term), _) => return Accumulated::Internal(term),
            (ExactTerm::TypedString, ExpressionTerm::StringLiteral(value)) => {
                ExpressionTerm::OtherTypedLiteral {
                    value,
                    datatype: xsd::STRING.into_owned(),
                }
            }
            (ExactTerm::TypedString | ExactTerm::SameAsValue, value) => value,
        })
    }
}

/// The terms so far, for DISTINCT. An expression always uses the same one of the two sets.
struct SeenTerms<T> {
    terms: FxHashSet<T>,
    values: FxHashSet<DistinctValue>,
}

impl<T> Default for SeenTerms<T> {
    fn default() -> Self {
        Self {
            terms: FxHashSet::default(),
            values: FxHashSet::default(),
        }
    }
}

impl<T: Eq + Hash> SeenTerms<T> {
    fn insert(&mut self, term: T) -> bool {
        self.terms.insert(term)
    }

    fn insert_value(&mut self, value: &ExpressionTerm) -> bool {
        self.values.insert(DistinctValue(value.clone()))
    }
}

/// A value that is only equal to the same term: a moment in two time zones is two terms.
struct DistinctValue(ExpressionTerm);

impl PartialEq for DistinctValue {
    fn eq(&self, other: &Self) -> bool {
        use ExpressionTerm as E;
        match (&self.0, &other.0) {
            (E::DateTimeLiteral(a), E::DateTimeLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "sep-0002")]
            (E::DateLiteral(a), E::DateLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "sep-0002")]
            (E::TimeLiteral(a), E::TimeLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "calendar-ext")]
            (E::GYearLiteral(a), E::GYearLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "calendar-ext")]
            (E::GYearMonthLiteral(a), E::GYearMonthLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "calendar-ext")]
            (E::GMonthLiteral(a), E::GMonthLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "calendar-ext")]
            (E::GMonthDayLiteral(a), E::GMonthDayLiteral(b)) => a.is_identical_with(*b),
            #[cfg(feature = "calendar-ext")]
            (E::GDayLiteral(a), E::GDayLiteral(b)) => a.is_identical_with(*b),
            (a, b) => a == b,
        }
    }
}

impl Eq for DistinctValue {}

impl Hash for DistinctValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// Evaluates the argument of GROUP_CONCAT to its text.
enum TextEvaluator<'a, T> {
    All(ExpressionEvaluator<'a, InternalTuple<T>, String>),
    /// The text if the term is new. The outer None is an expression error.
    Distinct(Rc<dyn Fn(&InternalTuple<T>, &mut SeenTerms<T>) -> Option<Option<String>> + 'a>),
}

impl<T> Clone for TextEvaluator<'_, T> {
    fn clone(&self) -> Self {
        match self {
            Self::All(evaluator) => Self::All(Rc::clone(evaluator)),
            Self::Distinct(evaluator) => Self::Distinct(Rc::clone(evaluator)),
        }
    }
}

/// Evaluates the argument of an aggregate to its value and its term.
enum KeptTermEvaluator<'a, T> {
    /// A variable has its term in the solution, so only the solutions that need the term
    /// or the value pay for it.
    Variable {
        term: ExpressionEvaluator<'a, InternalTuple<T>, T>,
        value: ExpressionEvaluator<'a, InternalTuple<T>, ExpressionTerm>,
    },
    /// An expression that can return a term which its value doesn't keep.
    Term {
        term: ExpressionEvaluator<'a, InternalTuple<T>, T>,
        value_of: Rc<dyn Fn(T) -> Option<ExpressionTerm> + 'a>,
    },
    /// An expression whose value says everything.
    Value(ExpressionEvaluator<'a, InternalTuple<T>, ExpressionTerm>),
    /// The text of `xsd:string(...)`.
    TypedString(ExpressionEvaluator<'a, InternalTuple<T>, String>),
}

impl<T> Clone for KeptTermEvaluator<'_, T> {
    fn clone(&self) -> Self {
        match self {
            Self::Variable { term, value } => Self::Variable {
                term: Rc::clone(term),
                value: Rc::clone(value),
            },
            Self::Term { term, value_of } => Self::Term {
                term: Rc::clone(term),
                value_of: Rc::clone(value_of),
            },
            Self::Value(value) => Self::Value(Rc::clone(value)),
            Self::TypedString(text) => Self::TypedString(Rc::clone(text)),
        }
    }
}

impl<T: Clone + Eq + Hash> KeptTermEvaluator<'_, T> {
    /// The value with its term if `keep` accepts the value. The outer None is an
    /// expression error.
    fn evaluate_if(
        &self,
        tuple: &InternalTuple<T>,
        keep: impl FnOnce(&ExpressionTerm) -> bool,
    ) -> Option<Option<Box<KeptTerm<T>>>> {
        let (value, exact) = match self {
            Self::Variable { term, value } => {
                let value = value(tuple)?;
                if !keep(&value) {
                    return Some(None);
                }
                let exact = ExactTerm::Internal(term(tuple)?);
                return Some(Some(Box::new(KeptTerm { exact, value })));
            }
            Self::Term { term, value_of } => {
                let term = term(tuple)?;
                (value_of(term.clone())?, ExactTerm::Internal(term))
            }
            Self::Value(value) => (value(tuple)?, ExactTerm::SameAsValue),
            Self::TypedString(text) => (
                ExpressionTerm::StringLiteral(text(tuple)?),
                ExactTerm::TypedString,
            ),
        };
        Some(keep(&value).then(|| Box::new(KeptTerm { exact, value })))
    }

    /// The value if its term is new in `seen`. The outer None is an expression error.
    fn evaluate_new(
        &self,
        tuple: &InternalTuple<T>,
        seen: &mut SeenTerms<T>,
    ) -> Option<Option<ExpressionTerm>> {
        let value = match self {
            Self::Variable { term, value } => {
                return Some(if seen.insert(term(tuple)?) {
                    Some(value(tuple)?)
                } else {
                    None
                });
            }
            Self::Term { term, value_of } => {
                let term = term(tuple)?;
                return Some(if seen.insert(term.clone()) {
                    Some(value_of(term)?)
                } else {
                    None
                });
            }
            Self::Value(value) => value(tuple)?,
            Self::TypedString(text) => ExpressionTerm::StringLiteral(text(tuple)?),
        };
        Some(seen.insert_value(&value).then_some(value))
    }
}

/// Tells for a solution where an expression has no value if a missing value is the reason.
type LacksValue<'a, T> = Rc<dyn Fn(&InternalTuple<T>) -> bool + 'a>;

enum AccumulatorWrapper<'a, T> {
    CountTuple {
        count: u64,
    },
    CountDistinctTuple {
        seen: FxHashSet<InternalTuple<T>>,
        count: u64,
    },
    CountInternal {
        evaluator: Rc<dyn Fn(&InternalTuple<T>) -> Option<T> + 'a>,
        count: u64,
    },
    CountDistinctInternal {
        seen: FxHashSet<T>,
        evaluator: Rc<dyn Fn(&InternalTuple<T>) -> Option<T> + 'a>,
        count: u64,
    },
    Sample {
        evaluator: KeptTermEvaluator<'a, T>,
        value: Option<Box<KeptTerm<T>>>,
    },
    /// MIN and MAX. The value is an error after the first expression error.
    Extreme {
        evaluator: KeptTermEvaluator<'a, T>,
        lacks_value: Option<LacksValue<'a, T>>,
        replace: Ordering,
        value: Result<Option<Box<KeptTerm<T>>>, ()>,
    },
    Expression {
        evaluator: Rc<dyn Fn(&InternalTuple<T>) -> Option<ExpressionTerm> + 'a>,
        lacks_value: Option<LacksValue<'a, T>>,
        accumulator: Option<Box<dyn Accumulator>>,
    },
    /// DISTINCT compares terms, not values: "1"^^xsd:long and "01"^^xsd:integer are two.
    DistinctExpression {
        seen: Box<SeenTerms<T>>,
        evaluator: KeptTermEvaluator<'a, T>,
        lacks_value: Option<LacksValue<'a, T>>,
        accumulator: Option<Box<dyn Accumulator>>,
    },
    /// Joins the text of every value and leaves out missing ones. The text is None before
    /// the first value, and an error after an expression error.
    GroupConcat {
        evaluator: TextEvaluator<'a, T>,
        lacks_value: LacksValue<'a, T>,
        /// For DISTINCT only.
        seen: Box<SeenTerms<T>>,
        separator: Rc<str>,
        text: Result<Option<String>, ()>,
    },
}

impl<T: Clone + Eq + Hash> AccumulatorWrapper<'_, T> {
    fn accumulate(&mut self, tuple: &InternalTuple<T>) {
        match self {
            Self::CountTuple { count } => {
                *count += 1;
            }
            Self::CountDistinctTuple { seen, count } => {
                if seen.insert(tuple.clone()) {
                    *count += 1;
                }
            }
            Self::CountInternal { evaluator, count } => {
                if evaluator(tuple).is_some() {
                    *count += 1;
                }
            }
            Self::CountDistinctInternal {
                seen,
                evaluator,
                count,
            } => {
                let Some(value) = evaluator(tuple) else {
                    return;
                };
                if seen.insert(value) {
                    *count += 1;
                }
            }
            Self::Sample { evaluator, value } => {
                if value.is_some() {
                    return; // We already got a value
                }
                *value = evaluator.evaluate_if(tuple, |_| true).flatten();
            }
            Self::Extreme {
                evaluator,
                lacks_value,
                replace,
                value,
            } => {
                let Ok(current) = value else {
                    return; // Already failed
                };
                let Some(element) = evaluator.evaluate_if(tuple, |element| {
                    current.as_ref().is_none_or(|current| {
                        cmp_terms(Some(element), Some(&current.value)) == *replace
                    })
                }) else {
                    if !lacks_value.as_ref().is_some_and(|lacks| lacks(tuple)) {
                        *value = Err(());
                    }
                    return;
                };
                if element.is_some() {
                    *current = element;
                }
            }
            Self::Expression {
                evaluator,
                lacks_value,
                accumulator,
            } => {
                if accumulator.is_none() {
                    return; // Already failed
                }
                let Some(value) = evaluator(tuple) else {
                    if !lacks_value.as_ref().is_some_and(|lacks| lacks(tuple)) {
                        *accumulator = None;
                    }
                    return;
                };
                let Some(accumulator) = accumulator else {
                    return;
                };
                accumulator.accumulate(value);
            }
            Self::DistinctExpression {
                seen,
                evaluator,
                lacks_value,
                accumulator,
            } => {
                if accumulator.is_none() {
                    return; // Already failed
                }
                let Some(value) = evaluator.evaluate_new(tuple, seen) else {
                    if !lacks_value.as_ref().is_some_and(|lacks| lacks(tuple)) {
                        *accumulator = None;
                    }
                    return;
                };
                let Some(accumulator) = accumulator else {
                    return;
                };
                if let Some(value) = value {
                    accumulator.accumulate(value);
                }
            }
            Self::GroupConcat {
                evaluator,
                lacks_value,
                seen,
                separator,
                text,
            } => {
                let Ok(current) = text else {
                    return; // Already failed
                };
                let value = match evaluator {
                    TextEvaluator::All(evaluator) => evaluator(tuple).map(Some),
                    TextEvaluator::Distinct(evaluator) => evaluator(tuple, seen),
                };
                let Some(value) = value else {
                    if !lacks_value(tuple) {
                        *text = Err(());
                    }
                    return;
                };
                let Some(value) = value else {
                    return; // Not new
                };
                if let Some(current) = current {
                    current.push_str(separator);
                    current.push_str(&value);
                } else {
                    *current = Some(value);
                }
            }
        }
    }

    fn finish(self) -> Option<Accumulated<T>> {
        Some(match self {
            Self::CountTuple { count, .. }
            | Self::CountDistinctTuple { count, .. }
            | Self::CountInternal { count, .. }
            | Self::CountDistinctInternal { count, .. } => Accumulated::Value(
                ExpressionTerm::IntegerLiteral(i64::try_from(count).ok()?.into()),
            ),
            Self::Sample { value, .. } => value?.into_term(),
            Self::Extreme { value, .. } => value.ok()??.into_term(),
            Self::GroupConcat { text, .. } => Accumulated::Value(ExpressionTerm::StringLiteral(
                text.ok()?.unwrap_or_default(),
            )),
            Self::Expression { accumulator, .. } | Self::DistinctExpression { accumulator, .. } => {
                Accumulated::Value(accumulator?.finish()?)
            }
        })
    }
}

trait Accumulator {
    fn accumulate(&mut self, element: ExpressionTerm);

    fn finish(&mut self) -> Option<ExpressionTerm>;
}

#[derive(Default, Debug)]
struct CountAccumulator {
    count: i64,
}

impl Accumulator for CountAccumulator {
    fn accumulate(&mut self, _element: ExpressionTerm) {
        self.count += 1;
    }

    fn finish(&mut self) -> Option<ExpressionTerm> {
        Some(ExpressionTerm::IntegerLiteral(self.count.into()))
    }
}

struct SumAccumulator {
    sum: Option<ExpressionTerm>,
}

impl Default for SumAccumulator {
    fn default() -> Self {
        Self {
            sum: Some(ExpressionTerm::IntegerLiteral(Integer::default())),
        }
    }
}

impl Accumulator for SumAccumulator {
    fn accumulate(&mut self, element: ExpressionTerm) {
        let Some(sum) = &mut self.sum else {
            return;
        };
        // The usual sums, without a copy of the sum. All others follow below.
        match (&mut *sum, &element) {
            (ExpressionTerm::IntegerLiteral(sum), ExpressionTerm::IntegerLiteral(element)) => {
                if let Some(value) = sum.checked_add(*element) {
                    *sum = value;
                    return;
                }
            }
            (ExpressionTerm::DecimalLiteral(sum), ExpressionTerm::DecimalLiteral(element)) => {
                if let Some(value) = sum.checked_add(*element) {
                    *sum = value;
                    return;
                }
            }
            (ExpressionTerm::DoubleLiteral(sum), ExpressionTerm::DoubleLiteral(element)) => {
                *sum = *sum + *element;
                return;
            }
            _ => (),
        }
        self.sum = if let Some(sum) = calculate(sum, &element, Operation::Add) {
            Some(sum)
        } else if let Some(operands) = NumericBinaryOperands::new(sum.clone(), element) {
            // TODO: unify with addition?
            match operands {
                NumericBinaryOperands::Float(v1, v2) => Some(ExpressionTerm::FloatLiteral(v1 + v2)),
                NumericBinaryOperands::Double(v1, v2) => {
                    Some(ExpressionTerm::DoubleLiteral(v1 + v2))
                }
                NumericBinaryOperands::Integer(v1, v2) => v1
                    .checked_add(v2)
                    .map(ExpressionTerm::IntegerLiteral)
                    .or_else(|| calculate_overflow(v1, v2, Operation::Add, true)),
                NumericBinaryOperands::Decimal(v1, v2) => v1
                    .checked_add(v2)
                    .map(ExpressionTerm::DecimalLiteral)
                    .or_else(|| calculate_overflow(v1, v2, Operation::Add, false)),
                #[cfg(feature = "sep-0002")]
                _ => None,
            }
        } else {
            None
        };
    }

    fn finish(&mut self) -> Option<ExpressionTerm> {
        self.sum.take()
    }
}

#[derive(Default)]
struct AvgAccumulator {
    sum: SumAccumulator,
    count: i64,
}

impl Accumulator for AvgAccumulator {
    fn accumulate(&mut self, element: ExpressionTerm) {
        self.sum.accumulate(element);
        self.count += 1;
    }

    fn finish(&mut self) -> Option<ExpressionTerm> {
        let sum = self.sum.finish()?;
        if self.count == 0 {
            return Some(ExpressionTerm::IntegerLiteral(0.into()));
        }
        // TODO: duration?
        let count = Integer::from(self.count);
        match sum {
            ExpressionTerm::FloatLiteral(sum) => {
                Some(ExpressionTerm::FloatLiteral(sum / Float::from(count)))
            }
            ExpressionTerm::DoubleLiteral(sum) => {
                Some(ExpressionTerm::DoubleLiteral(sum / Double::from(count)))
            }
            ExpressionTerm::IntegerLiteral(sum) => Decimal::from(sum)
                .checked_div(count)
                .map(ExpressionTerm::DecimalLiteral)
                .or_else(|| calculate_overflow(sum, count, Operation::Divide, true)),
            ExpressionTerm::DecimalLiteral(sum) => sum
                .checked_div(count)
                .map(ExpressionTerm::DecimalLiteral)
                .or_else(|| calculate_overflow(sum, count, Operation::Divide, false)),
            sum => calculate(
                &sum,
                &ExpressionTerm::IntegerLiteral(count),
                Operation::Divide,
            ),
        }
    }
}

#[expect(clippy::option_option)]
struct CustomAccumulator(Box<dyn AggregateFunctionAccumulator + Send + Sync>);

impl Accumulator for CustomAccumulator {
    fn accumulate(&mut self, element: ExpressionTerm) {
        self.0.accumulate(element.into())
    }

    fn finish(&mut self) -> Option<ExpressionTerm> {
        Some(self.0.finish()?.into())
    }
}

fn encode_variable(variables: &mut Vec<Variable>, variable: &Variable) -> usize {
    if let Some(key) = slice_key(variables, variable) {
        key
    } else {
        variables.push(variable.clone());
        variables.len() - 1
    }
}

fn bnode_key(blank_nodes: &mut Vec<BlankNode>, blank_node: &BlankNode) -> usize {
    if let Some(key) = slice_key(blank_nodes, blank_node) {
        key
    } else {
        blank_nodes.push(blank_node.clone());
        blank_nodes.len() - 1
    }
}

fn slice_key<T: Eq>(slice: &[T], element: &T) -> Option<usize> {
    for (i, item) in slice.iter().enumerate() {
        if item == element {
            return Some(i);
        }
    }
    None
}

/// Comparison for ordering
///
/// Must be a super order of the one used for the <= operator
fn cmp_terms(a: Option<&ExpressionTerm>, b: Option<&ExpressionTerm>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => match a {
            ExpressionTerm::BlankNode(a) => match b {
                ExpressionTerm::BlankNode(b) => a.as_str().cmp(b.as_str()),
                _ => Ordering::Less,
            },
            ExpressionTerm::NamedNode(a) => match b {
                ExpressionTerm::BlankNode(_) => Ordering::Greater,
                ExpressionTerm::NamedNode(b) => a.as_str().cmp(b.as_str()),
                _ => Ordering::Less,
            },
            #[cfg(feature = "sparql-12")]
            ExpressionTerm::Triple(a) => match b {
                ExpressionTerm::Triple(b) => cmp_triples(a, b),
                _ => Ordering::Greater,
            },
            _ => match b {
                ExpressionTerm::NamedNode(_) | ExpressionTerm::BlankNode(_) => Ordering::Greater,
                #[cfg(feature = "sparql-12")]
                ExpressionTerm::Triple(_) => Ordering::Less,
                _ => cmp_literals(a, b),
            },
        },
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

/// Compares two values of one common type directly. The result is that of
/// [`cmp_literals_by_key`], which serves all other pairs.
#[inline]
pub(crate) fn cmp_literals(a: &ExpressionTerm, b: &ExpressionTerm) -> Ordering {
    match (a, b) {
        (ExpressionTerm::IntegerLiteral(a), ExpressionTerm::IntegerLiteral(b)) => a.cmp(b),
        (ExpressionTerm::StringLiteral(a), ExpressionTerm::StringLiteral(b)) => a.cmp(b),
        (
            ExpressionTerm::LangStringLiteral {
                value: a,
                language: a_language,
            },
            ExpressionTerm::LangStringLiteral {
                value: b,
                language: b_language,
            },
        ) => a_language.cmp(b_language).then_with(|| a.cmp(b)),
        (ExpressionTerm::DecimalLiteral(a), ExpressionTerm::DecimalLiteral(b)) => a.cmp(b),
        (ExpressionTerm::DoubleLiteral(a), ExpressionTerm::DoubleLiteral(b)) => cmp_doubles(*a, *b),
        (ExpressionTerm::FloatLiteral(a), ExpressionTerm::FloatLiteral(b)) => {
            cmp_doubles((*a).into(), (*b).into())
        }
        (ExpressionTerm::BooleanLiteral(a), ExpressionTerm::BooleanLiteral(b)) => a.cmp(b),
        (ExpressionTerm::DateTimeLiteral(a), ExpressionTerm::DateTimeLiteral(b)) => {
            calendar_key(a.to_be_bytes()).cmp(&calendar_key(b.to_be_bytes()))
        }
        #[cfg(feature = "sep-0002")]
        (ExpressionTerm::DateLiteral(a), ExpressionTerm::DateLiteral(b)) => {
            calendar_key(a.to_be_bytes()).cmp(&calendar_key(b.to_be_bytes()))
        }
        #[cfg(feature = "sep-0002")]
        (ExpressionTerm::TimeLiteral(a), ExpressionTerm::TimeLiteral(b)) => {
            calendar_key(a.to_be_bytes()).cmp(&calendar_key(b.to_be_bytes()))
        }
        _ => cmp_literals_by_key(a, b),
    }
}

/// The order of any two literals: first by group, then by value.
#[inline(never)]
pub(crate) fn cmp_literals_by_key(a: &ExpressionTerm, b: &ExpressionTerm) -> Ordering {
    let (a_key, b_key) = (LiteralSortKey::new(a), LiteralSortKey::new(b));
    sort_group(a, &a_key)
        .cmp(sort_group(b, &b_key))
        .then_with(|| a_key.cmp(&b_key))
}

/// NaN is last, and equal to itself.
#[inline]
fn cmp_doubles(a: Double, b: Double) -> Ordering {
    a.partial_cmp(&b)
        .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
}

/// The moment of an encoded date or time, and whether it has a time zone.
#[inline]
fn calendar_key(bytes: [u8; 18]) -> (i128, bool) {
    // The encoded timestamp is UTC-normalized when a timezone is present.
    // Use UTC for ordering unzoned values, breaking ties by timezone presence.
    let (timestamp, timezone) = bytes.split_first_chunk::<16>().unwrap();
    (
        i128::from_be_bytes(*timestamp),
        timezone != i16::MIN.to_be_bytes(),
    )
}

/// Literals of different types follow each other by datatype IRI, as in RDFLib. RDFLib
/// also compares numbers of all types by value. Both rules together are no order: an
/// xsd:duration comes after 1.5 and before 1. So all numbers stand where xsd:integer does.
fn sort_group<'a>(term: &'a ExpressionTerm, key: &LiteralSortKey<'_>) -> &'a str {
    // A number of any size and its fixed-size neighbours are one group.
    if matches!(key, LiteralSortKey::Numeric(_)) {
        return xsd::INTEGER.as_str();
    }
    match term {
        ExpressionTerm::BooleanLiteral(_) => xsd::BOOLEAN.as_str(),
        ExpressionTerm::DateTimeLiteral(_) => xsd::DATE_TIME.as_str(),
        #[cfg(feature = "sep-0002")]
        ExpressionTerm::DateLiteral(_) => xsd::DATE.as_str(),
        #[cfg(feature = "sep-0002")]
        ExpressionTerm::TimeLiteral(_) => xsd::TIME.as_str(),
        #[cfg(feature = "calendar-ext")]
        ExpressionTerm::GYearLiteral(_) => xsd::G_YEAR.as_str(),
        #[cfg(feature = "calendar-ext")]
        ExpressionTerm::GYearMonthLiteral(_) => xsd::G_YEAR_MONTH.as_str(),
        #[cfg(feature = "calendar-ext")]
        ExpressionTerm::GMonthLiteral(_) => xsd::G_MONTH.as_str(),
        #[cfg(feature = "calendar-ext")]
        ExpressionTerm::GMonthDayLiteral(_) => xsd::G_MONTH_DAY.as_str(),
        #[cfg(feature = "calendar-ext")]
        ExpressionTerm::GDayLiteral(_) => xsd::G_DAY.as_str(),
        #[cfg(feature = "sep-0002")]
        ExpressionTerm::DurationLiteral(_) => xsd::DURATION.as_str(),
        #[cfg(feature = "sep-0002")]
        ExpressionTerm::YearMonthDurationLiteral(_) => xsd::YEAR_MONTH_DURATION.as_str(),
        #[cfg(feature = "sep-0002")]
        ExpressionTerm::DayTimeDurationLiteral(_) => xsd::DAY_TIME_DURATION.as_str(),
        ExpressionTerm::OtherTypedLiteral { datatype, .. } => datatype.as_str(),
        _ => xsd::STRING.as_str(),
    }
}

// The order of two literals of one group. Values that are no valid number, boolean or
// date of their datatype follow the valid ones.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum LiteralSortKey<'a> {
    Boolean(bool),
    Calendar(NamedNodeRef<'static>, i128, bool),
    #[cfg(feature = "sep-0002")]
    Duration(i128, Decimal),
    Numeric(NumericSortKey),
    // Datatype, language, value and direction. Texts with a language follow the other
    // strings, and the language goes before the text, as in RDFLib.
    Lexical(
        NamedNodeRef<'a>,
        Option<Language<&'a str>>,
        &'a str,
        Option<&'static str>,
    ),
}

impl<'a> LiteralSortKey<'a> {
    fn new(term: &'a ExpressionTerm) -> Self {
        if let Some(value) = exact_value(term) {
            return Self::Numeric(NumericSortKey::Big(value));
        }
        match term {
            ExpressionTerm::IntegerLiteral(value) => {
                Self::Numeric(NumericSortKey::Decimal((*value).into()))
            }
            ExpressionTerm::DecimalLiteral(value) => Self::Numeric(NumericSortKey::Decimal(*value)),
            ExpressionTerm::FloatLiteral(value) => {
                Self::Numeric(NumericSortKey::Double((*value).into()))
            }
            ExpressionTerm::DoubleLiteral(value) => Self::Numeric(NumericSortKey::Double(*value)),
            ExpressionTerm::BooleanLiteral(value) => Self::Boolean((*value).into()),
            ExpressionTerm::DateTimeLiteral(value) => {
                Self::calendar(xsd::DATE_TIME, value.to_be_bytes())
            }
            #[cfg(feature = "sep-0002")]
            ExpressionTerm::DateLiteral(value) => Self::calendar(xsd::DATE, value.to_be_bytes()),
            #[cfg(feature = "sep-0002")]
            ExpressionTerm::TimeLiteral(value) => Self::calendar(xsd::TIME, value.to_be_bytes()),
            #[cfg(feature = "calendar-ext")]
            ExpressionTerm::GYearLiteral(value) => Self::calendar(xsd::G_YEAR, value.to_be_bytes()),
            #[cfg(feature = "calendar-ext")]
            ExpressionTerm::GYearMonthLiteral(value) => {
                Self::calendar(xsd::G_YEAR_MONTH, value.to_be_bytes())
            }
            #[cfg(feature = "calendar-ext")]
            ExpressionTerm::GMonthLiteral(value) => {
                Self::calendar(xsd::G_MONTH, value.to_be_bytes())
            }
            #[cfg(feature = "calendar-ext")]
            ExpressionTerm::GMonthDayLiteral(value) => {
                Self::calendar(xsd::G_MONTH_DAY, value.to_be_bytes())
            }
            #[cfg(feature = "calendar-ext")]
            ExpressionTerm::GDayLiteral(value) => Self::calendar(xsd::G_DAY, value.to_be_bytes()),
            #[cfg(feature = "sep-0002")]
            ExpressionTerm::DurationLiteral(value) => Self::duration(*value),
            #[cfg(feature = "sep-0002")]
            ExpressionTerm::YearMonthDurationLiteral(value) => Self::duration((*value).into()),
            #[cfg(feature = "sep-0002")]
            ExpressionTerm::DayTimeDurationLiteral(value) => Self::duration((*value).into()),
            ExpressionTerm::StringLiteral(value) => Self::Lexical(xsd::STRING, None, value, None),
            ExpressionTerm::LangStringLiteral { value, language } => {
                Self::Lexical(xsd::STRING, Some(language.as_ref()), value, None)
            }
            #[cfg(feature = "sparql-12")]
            ExpressionTerm::DirLangStringLiteral {
                value,
                language,
                direction,
            } => Self::Lexical(
                xsd::STRING,
                Some(language.as_ref()),
                value,
                Some(match direction {
                    BaseDirection::Ltr => "ltr",
                    BaseDirection::Rtl => "rtl",
                }),
            ),
            ExpressionTerm::OtherTypedLiteral { value, datatype } => {
                Self::Lexical(datatype.as_ref(), None, value, None)
            }
            ExpressionTerm::BlankNode(_) | ExpressionTerm::NamedNode(_) => {
                unreachable!("expected a literal")
            }
            #[cfg(feature = "sparql-12")]
            ExpressionTerm::Triple(_) => unreachable!("expected a literal"),
        }
    }

    fn calendar(datatype: NamedNodeRef<'static>, bytes: [u8; 18]) -> Self {
        let (timestamp, has_timezone) = calendar_key(bytes);
        Self::Calendar(datatype, timestamp, has_timezone)
    }

    #[cfg(feature = "sep-0002")]
    fn duration(duration: Duration) -> Self {
        const MONTHS_PER_CYCLE: i64 = 400 * 12;
        const DAYS_PER_CYCLE: i128 = 146_097;
        const SECONDS_PER_DAY: i64 = 86_400;
        // Measure months from a fixed calendar date. A Gregorian cycle has an exact
        // length, so only the remaining months need date arithmetic.
        let reference = DateTime::from_be_bytes([0; 18]); // 0001-01-01T00:00:00Z
        let months = duration.years() * 12 + duration.months();
        let cycles = i128::from(months.div_euclid(MONTHS_PER_CYCLE));
        let remaining_months = YearMonthDuration::new(months.rem_euclid(MONTHS_PER_CYCLE));
        let remaining_days = reference
            .checked_add_year_month_duration(remaining_months)
            .unwrap()
            .checked_sub(reference)
            .unwrap()
            .days();
        let seconds = duration
            .seconds()
            .checked_add(duration.hours() * 3600 + duration.minutes() * 60)
            .unwrap();

        // Keep the seconds within a day nonnegative so the tuple sorts chronologically.
        Self::Duration(
            cycles * DAYS_PER_CYCLE + i128::from(remaining_days) + i128::from(duration.days())
                - i128::from(seconds.is_negative()),
            seconds.checked_rem_euclid(SECONDS_PER_DAY).unwrap(),
        )
    }
}

enum NumericSortKey {
    Decimal(Decimal),
    Big(BigDecimal),
    Double(Double),
}

impl Ord for NumericSortKey {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Decimal(a), Self::Decimal(b)) => a.cmp(b),
            (Self::Decimal(a), Self::Double(b)) => cmp_decimal_and_double(*a, *b),
            (Self::Double(a), Self::Decimal(b)) => cmp_decimal_and_double(*b, *a).reverse(),
            (Self::Big(a), Self::Big(b)) => a.cmp(b),
            (Self::Big(a), Self::Decimal(b)) => a.cmp(&exact_decimal(*b)),
            (Self::Decimal(a), Self::Big(b)) => exact_decimal(*a).cmp(b),
            (Self::Big(a), Self::Double(b)) => cmp_exact_and_double(a, *b),
            (Self::Double(a), Self::Big(b)) => cmp_exact_and_double(b, *a).reverse(),
            (Self::Double(a), Self::Double(b)) => cmp_doubles(*a, *b),
        }
    }
}

impl PartialOrd for NumericSortKey {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for NumericSortKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for NumericSortKey {}

fn cmp_decimal_and_double(decimal: Decimal, double: Double) -> Ordering {
    // Decimal encodes a signed integer in units of 10^-18.
    const DECIMAL_SCALE: u128 = 1_000_000_000_000_000_000;

    let double = f64::from(double);
    if double.is_nan() || double == f64::INFINITY {
        return Ordering::Less;
    }
    if double == f64::NEG_INFINITY {
        return Ordering::Greater;
    }

    let value = i128::from_be_bytes(decimal.to_be_bytes());
    let negative = value < 0;
    let double_negative = double < 0.0;
    if negative != double_negative {
        return double_negative.cmp(&negative);
    }

    // Express the double's magnitude in decimal units as scaled × 2^exponent.
    let bits = double.to_bits();
    let biased_exponent = i32::try_from((bits >> 52) & 0x7ff).unwrap();
    let fraction = bits & ((1 << 52) - 1);
    let significand = fraction | (u64::from(biased_exponent != 0) << 52);
    let scaled = u128::from(significand) * DECIMAL_SCALE;
    let magnitude = value.unsigned_abs();
    let exponent = biased_exponent.max(1) - 1023 - 52;

    // Move the power of two to the numerator where it becomes a right shift.
    // A nonzero remainder puts the shifted value above its integer quotient.
    let swapped = exponent < 0;
    let (numerator, integer) = if swapped {
        (scaled, magnitude)
    } else {
        (magnitude, scaled)
    };
    let shift = exponent.unsigned_abs();
    let quotient = numerator.checked_shr(shift).unwrap_or_default();
    let has_remainder = numerator != 0 && shift > numerator.trailing_zeros();
    let order = (quotient, has_remainder).cmp(&(integer, false));
    if swapped == negative {
        order
    } else {
        order.reverse()
    }
}

#[cfg(feature = "sparql-12")]
fn cmp_triples(a: &ExpressionTriple, b: &ExpressionTriple) -> Ordering {
    match match &a.subject {
        NamedOrBlankNode::BlankNode(a) => match &b.subject {
            NamedOrBlankNode::BlankNode(b) => a.as_str().cmp(b.as_str()),
            NamedOrBlankNode::NamedNode(_) => Ordering::Less,
        },
        NamedOrBlankNode::NamedNode(a) => match &b.subject {
            NamedOrBlankNode::BlankNode(_) => Ordering::Greater,
            NamedOrBlankNode::NamedNode(b) => a.as_str().cmp(b.as_str()),
        },
    } {
        Ordering::Equal => match a.predicate.as_str().cmp(b.predicate.as_str()) {
            Ordering::Equal => cmp_terms(Some(&a.object), Some(&b.object)),
            o => o,
        },
        o => o,
    }
}

enum TupleSelector<T> {
    Constant(T),
    Variable(usize),
    /// The graph that a `GRAPH ?g` group is evaluated for.
    ActiveGraph(ActiveGraph<T>),
    #[cfg(feature = "sparql-12")]
    TriplePattern(Rc<TripleTupleSelector<T>>),
}

impl<T> TupleSelector<T> {
    fn from_ground_term_pattern<'a>(
        term_pattern: &GroundTermPattern,
        variables: &mut Vec<Variable>,
        dataset: &EvalDataset<'a, impl QueryableDataset<'a, InternalTerm = T>>,
    ) -> Result<Self, QueryEvaluationError> {
        Ok(match term_pattern {
            GroundTermPattern::Variable(variable) => {
                Self::Variable(encode_variable(variables, variable))
            }
            GroundTermPattern::NamedNode(term) => {
                Self::Constant(dataset.internalize_term(term.as_ref().into())?)
            }
            GroundTermPattern::Literal(term) => {
                Self::Constant(dataset.internalize_term(term.as_ref().into())?)
            }
            #[cfg(feature = "sparql-12")]
            GroundTermPattern::Triple(triple) => {
                match (
                    Self::from_ground_term_pattern(&triple.subject, variables, dataset)?,
                    Self::from_named_node_pattern(&triple.predicate, variables, dataset)?,
                    Self::from_ground_term_pattern(&triple.object, variables, dataset)?,
                ) {
                    (
                        Self::Constant(subject),
                        Self::Constant(predicate),
                        Self::Constant(object),
                    ) => Self::Constant(
                        dataset.internalize_expression_term(
                            ExpressionTriple::new(
                                dataset.externalize_expression_term(subject)?,
                                dataset.externalize_expression_term(predicate)?,
                                dataset.externalize_expression_term(object)?,
                            )
                            .ok_or_else(|| QueryEvaluationError::InvalidStorageTripleTerm)?
                            .into(),
                        )?,
                    ),
                    (subject, predicate, object) => {
                        Self::TriplePattern(Rc::new(TripleTupleSelector {
                            subject,
                            predicate,
                            object,
                        }))
                    }
                }
            }
        })
    }

    fn from_named_node_pattern<'a>(
        named_node_pattern: &NamedNodePattern,
        variables: &mut Vec<Variable>,
        dataset: &EvalDataset<'a, impl QueryableDataset<'a, InternalTerm = T>>,
    ) -> Result<Self, QueryEvaluationError> {
        Ok(match named_node_pattern {
            NamedNodePattern::Variable(variable) => {
                Self::Variable(encode_variable(variables, variable))
            }
            NamedNodePattern::NamedNode(term) => {
                Self::Constant(dataset.internalize_term(term.as_ref().into())?)
            }
        })
    }
}

impl<T: Clone> TupleSelector<T> {
    #[cfg_attr(
        not(feature = "sparql-12"),
        expect(
            unused_lifetimes,
            clippy::unnecessary_wraps,
            clippy::extra_unused_lifetimes
        )
    )]
    fn get_pattern_value<'a>(
        &self,
        tuple: &InternalTuple<T>,
        #[cfg(feature = "sparql-12")] dataset: &EvalDataset<
            'a,
            impl QueryableDataset<'a, InternalTerm = T>,
        >,
    ) -> Result<Option<T>, QueryEvaluationError> {
        Ok(match self {
            Self::Constant(c) => Some(c.clone()),
            Self::Variable(v) => tuple.get(*v).cloned(),
            Self::ActiveGraph(graph) => graph.get(),
            #[cfg(feature = "sparql-12")]
            Self::TriplePattern(triple) => {
                let Some(subject) = triple.subject.get_pattern_value(tuple, dataset)? else {
                    return Ok(None);
                };
                let Some(predicate) = triple.predicate.get_pattern_value(tuple, dataset)? else {
                    return Ok(None);
                };
                let Some(object) = triple.object.get_pattern_value(tuple, dataset)? else {
                    return Ok(None);
                };
                Some(
                    dataset.internalize_expression_term(
                        ExpressionTriple::new(
                            dataset.externalize_expression_term(subject)?,
                            dataset.externalize_expression_term(predicate)?,
                            dataset.externalize_expression_term(object)?,
                        )
                        .ok_or(QueryEvaluationError::InvalidStorageTripleTerm)?
                        .into(),
                    )?,
                )
            }
        })
    }
}

impl<T: Clone> Clone for TupleSelector<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Constant(c) => Self::Constant(c.clone()),
            Self::Variable(v) => Self::Variable(*v),
            Self::ActiveGraph(graph) => Self::ActiveGraph(graph.clone()),
            #[cfg(feature = "sparql-12")]
            Self::TriplePattern(t) => Self::TriplePattern(Rc::clone(t)),
        }
    }
}

#[cfg(feature = "sparql-12")]
struct TripleTupleSelector<T> {
    subject: TupleSelector<T>,
    predicate: TupleSelector<T>,
    object: TupleSelector<T>,
}

#[cfg_attr(not(feature = "sparql-12"), expect(clippy::unnecessary_wraps))]
fn put_pattern_value<'a, D: QueryableDataset<'a>>(
    selector: &TupleSelector<D::InternalTerm>,
    value: D::InternalTerm,
    tuple: &mut InternalTuple<D::InternalTerm>,
    #[cfg(feature = "sparql-12")] dataset: &EvalDataset<'a, D>,
) -> Result<bool, QueryEvaluationError> {
    Ok(match selector {
        TupleSelector::Constant(c) => *c == value,
        // Only this graph was read.
        TupleSelector::ActiveGraph(_) => true,
        TupleSelector::Variable(v) => {
            if let Some(old) = tuple.get(*v) {
                value == *old
            } else {
                tuple.set(*v, value);
                true
            }
        }
        #[cfg(feature = "sparql-12")]
        TupleSelector::TriplePattern(triple) => {
            let ExpressionTerm::Triple(value) = dataset.externalize_expression_term(value)? else {
                return Ok(false);
            };
            put_pattern_value(
                &triple.subject,
                dataset.internalize_expression_term(value.subject.into())?,
                tuple,
                dataset,
            )? && put_pattern_value(
                &triple.predicate,
                dataset.internalize_expression_term(value.predicate.into())?,
                tuple,
                dataset,
            )? && put_pattern_value(
                &triple.object,
                dataset.internalize_expression_term(value.object)?,
                tuple,
                dataset,
            )?
        }
    })
}

/// Whether MINUS leaves out a row. If `shared` is given, it only looks at those variables.
pub fn are_compatible_and_not_disjointed<T: Clone + Eq>(
    a: &InternalTuple<T>,
    b: &InternalTuple<T>,
    unshared: &[usize],
    shared: Option<&[usize]>,
) -> bool {
    let mut found_intersection = false;
    // This runs for every pair of rows if there is no key, so it copies no value.
    for (position, (a_value, b_value)) in a.inner.iter().zip(&b.inner).enumerate() {
        if let (Some(a_value), Some(b_value)) = (a_value, b_value)
            && shared.is_none_or(|shared| shared.contains(&position))
        {
            if a_value == b_value {
                found_intersection |= !unshared.contains(&position);
            } else {
                return false;
            }
        }
    }
    found_intersection
}

pub enum PropertyPath<T> {
    Path(T),
    Reverse(Rc<Self>),
    Sequence(Rc<Self>, Rc<Self>),
    Alternative(Rc<Self>, Rc<Self>),
    ZeroOrMore(Rc<Self>),
    OneOrMore(Rc<Self>),
    ZeroOrOne(Rc<Self>),
    NegatedPropertySet(Rc<[T]>),
}

struct PathEvaluator<'a, D: QueryableDataset<'a>> {
    dataset: EvalDataset<'a, D>,
    /// The fixed ends of the path, which reach themselves without being in the graph.
    fixed_ends: Rc<[D::InternalTerm]>,
}

impl<'a, D: QueryableDataset<'a>> PathEvaluator<'a, D> {
    fn eval_closed_in_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        start: &D::InternalTerm,
        end: &D::InternalTerm,
        graph_name: Option<&D::InternalTerm>,
    ) -> Result<bool, QueryEvaluationError> {
        Ok(match path {
            PropertyPath::Path(p) => self
                .dataset
                .internal_quads_for_pattern(Some(start), Some(p), Some(end), Some(graph_name))
                .next()
                .transpose()?
                .is_some(),
            PropertyPath::Reverse(p) => self.eval_closed_in_graph(p, end, start, graph_name)?,
            PropertyPath::Sequence(a, b) => self
                .eval_from_in_graph(a, start, graph_name)
                .find_map(|middle| {
                    middle
                        .and_then(|middle| {
                            Ok(self
                                .eval_closed_in_graph(b, &middle, end, graph_name)?
                                .then_some(()))
                        })
                        .transpose()
                })
                .transpose()?
                .is_some(),
            PropertyPath::Alternative(a, b) => {
                self.eval_closed_in_graph(a, start, end, graph_name)?
                    || self.eval_closed_in_graph(b, start, end, graph_name)?
            }
            PropertyPath::ZeroOrMore(p) => {
                if start == end {
                    self.reaches_itself_in_graph(start, graph_name)?
                } else {
                    look_in_transitive_closure(
                        self.eval_from_in_graph(p, start, graph_name),
                        move |e| self.eval_from_in_graph(p, &e, graph_name),
                        end,
                    )?
                }
            }
            PropertyPath::OneOrMore(p) => look_in_transitive_closure(
                self.eval_from_in_graph(p, start, graph_name),
                move |e| self.eval_from_in_graph(p, &e, graph_name),
                end,
            )?,
            PropertyPath::ZeroOrOne(p) => {
                if start == end {
                    self.reaches_itself_in_graph(start, graph_name)
                } else {
                    self.eval_closed_in_graph(p, start, end, graph_name)
                }?
            }
            PropertyPath::NegatedPropertySet(ps) => self
                .dataset
                .internal_quads_for_pattern(Some(start), None, Some(end), Some(graph_name))
                .find_map(move |t| match t {
                    Ok(t) => {
                        if ps.contains(&t.predicate) {
                            None
                        } else {
                            Some(Ok(()))
                        }
                    }
                    Err(e) => Some(Err(e)),
                })
                .transpose()?
                .is_some(),
        })
    }

    fn eval_closed_in_unknown_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        start: &D::InternalTerm,
        end: &D::InternalTerm,
    ) -> Box<dyn Iterator<Item = Result<Option<D::InternalTerm>, QueryEvaluationError>> + 'a> {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(Some(start), Some(p), Some(end), None)
                    .map(|t| Ok(t?.graph_name)),
            ),
            PropertyPath::Reverse(p) => self.eval_closed_in_unknown_graph(p, end, start),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let b = Rc::clone(b);
                let end = end.clone();
                Box::new(self.eval_from_in_unknown_graph(a, start).flat_map_ok(
                    move |(middle, graph_name)| {
                        eval.eval_closed_in_graph(&b, &middle, &end, graph_name.as_ref())
                            .map(|is_found| is_found.then_some(graph_name))
                            .transpose()
                    },
                ))
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_closed_in_unknown_graph(a, start, end)
                    .chain(self.eval_closed_in_unknown_graph(b, start, end)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                let eval = self.clone();
                let start2 = start.clone();
                let end = end.clone();
                let p = Rc::clone(p);
                self.run_in_graphs_where_term_reaches_itself(start, move |graph_name| {
                    look_in_transitive_closure(
                        Some(Ok(start2.clone())),
                        |e| eval.eval_from_in_graph(&p, &e, graph_name.as_ref()),
                        &end,
                    )
                    .map(|is_found| is_found.then_some(graph_name))
                    .transpose()
                })
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let end = end.clone();
                let p = Rc::clone(p);
                Box::new(
                    self.eval_from_in_unknown_graph(&p, start)
                        .filter_map(move |r| {
                            r.and_then(|(start, graph_name)| {
                                look_in_transitive_closure(
                                    Some(Ok(start)),
                                    |e| eval.eval_from_in_graph(&p, &e, graph_name.as_ref()),
                                    &end,
                                )
                                .map(|is_found| is_found.then_some(graph_name))
                            })
                            .transpose()
                        }),
                )
            }
            PropertyPath::ZeroOrOne(p) => {
                if start == end {
                    self.run_in_graphs_where_term_reaches_itself(start, |graph_name| {
                        Some(Ok(graph_name))
                    })
                } else {
                    let eval = self.clone();
                    let start2 = start.clone();
                    let end = end.clone();
                    let p = Rc::clone(p);
                    self.run_in_graphs_where_term_reaches_itself(start, move |graph_name| {
                        eval.eval_closed_in_graph(&p, &start2, &end, graph_name.as_ref())
                            .map(|is_found| is_found.then_some(graph_name))
                            .transpose()
                    })
                }
            }
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(Some(start), None, Some(end), None)
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok(t.graph_name))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn eval_from_in_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        start: &D::InternalTerm,
        graph_name: Option<&D::InternalTerm>,
    ) -> Box<dyn Iterator<Item = Result<D::InternalTerm, QueryEvaluationError>> + 'a> {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(Some(start), Some(p), None, Some(graph_name))
                    .map(|t| Ok(t?.object)),
            ),
            PropertyPath::Reverse(p) => self.eval_to_in_graph(p, start, graph_name),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let b = Rc::clone(b);
                let graph_name2 = graph_name.cloned();
                Box::new(
                    self.eval_from_in_graph(a, start, graph_name)
                        .flat_map_ok(move |middle| {
                            eval.eval_from_in_graph(&b, &middle, graph_name2.as_ref())
                        }),
                )
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_from_in_graph(a, start, graph_name)
                    .chain(self.eval_from_in_graph(b, start, graph_name)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                self.run_if_term_reaches_itself_in_graph(start, graph_name, || {
                    let eval = self.clone();
                    let p = Rc::clone(p);
                    let graph_name2 = graph_name.cloned();
                    transitive_closure(Some(Ok(start.clone())), move |e| {
                        eval.eval_from_in_graph(&p, &e, graph_name2.as_ref())
                    })
                })
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                let graph_name2 = graph_name.cloned();
                Box::new(transitive_closure(
                    self.eval_from_in_graph(&p, start, graph_name),
                    move |e| eval.eval_from_in_graph(&p, &e, graph_name2.as_ref()),
                ))
            }
            PropertyPath::ZeroOrOne(p) => {
                self.run_if_term_reaches_itself_in_graph(start, graph_name, || {
                    hash_deduplicate(
                        once(Ok(start.clone()))
                            .chain(self.eval_from_in_graph(p, start, graph_name)),
                    )
                })
            }
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(Some(start), None, None, Some(graph_name))
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok(t.object))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn eval_from_in_unknown_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        start: &D::InternalTerm,
    ) -> Box<
        dyn Iterator<
                Item = Result<(D::InternalTerm, Option<D::InternalTerm>), QueryEvaluationError>,
            > + 'a,
    > {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(Some(start), Some(p), None, None)
                    .map(|t| {
                        let t = t?;
                        Ok((t.object, t.graph_name))
                    }),
            ),
            PropertyPath::Reverse(p) => self.eval_to_in_unknown_graph(p, start),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let b = Rc::clone(b);
                Box::new(self.eval_from_in_unknown_graph(a, start).flat_map_ok(
                    move |(middle, graph_name)| {
                        eval.eval_from_in_graph(&b, &middle, graph_name.as_ref())
                            .map(move |end| Ok((end?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_from_in_unknown_graph(a, start)
                    .chain(self.eval_from_in_unknown_graph(b, start)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                let start2 = start.clone();
                let eval = self.clone();
                let p = Rc::clone(p);
                self.run_in_graphs_where_term_reaches_itself(start, move |graph_name| {
                    let eval = eval.clone();
                    let p = Rc::clone(&p);
                    let graph_name2 = graph_name.clone();
                    transitive_closure(Some(Ok(start2.clone())), move |e| {
                        eval.eval_from_in_graph(&p, &e, graph_name2.as_ref())
                    })
                    .map(move |e| Ok((e?, graph_name.clone())))
                })
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                Box::new(transitive_closure(
                    self.eval_from_in_unknown_graph(&p, start),
                    move |(e, graph_name)| {
                        eval.eval_from_in_graph(&p, &e, graph_name.as_ref())
                            .map(move |e| Ok((e?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::ZeroOrOne(p) => {
                let eval = self.clone();
                let start2 = start.clone();
                let p = Rc::clone(p);
                self.run_in_graphs_where_term_reaches_itself(start, move |graph_name| {
                    hash_deduplicate(once(Ok(start2.clone())).chain(eval.eval_from_in_graph(
                        &p,
                        &start2,
                        graph_name.as_ref(),
                    )))
                    .map(move |e| Ok((e?, graph_name.clone())))
                })
            }
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(Some(start), None, None, None)
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok((t.object, t.graph_name)))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn eval_to_in_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        end: &D::InternalTerm,
        graph_name: Option<&D::InternalTerm>,
    ) -> Box<dyn Iterator<Item = Result<D::InternalTerm, QueryEvaluationError>> + 'a> {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(None, Some(p), Some(end), Some(graph_name))
                    .map(|t| Ok(t?.subject)),
            ),
            PropertyPath::Reverse(p) => self.eval_from_in_graph(p, end, graph_name),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let a = Rc::clone(a);
                let graph_name2 = graph_name.cloned();
                Box::new(
                    self.eval_to_in_graph(b, end, graph_name)
                        .flat_map_ok(move |middle| {
                            eval.eval_to_in_graph(&a, &middle, graph_name2.as_ref())
                        }),
                )
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_to_in_graph(a, end, graph_name)
                    .chain(self.eval_to_in_graph(b, end, graph_name)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                self.run_if_term_reaches_itself_in_graph(end, graph_name, || {
                    let eval = self.clone();
                    let p = Rc::clone(p);
                    let graph_name2 = graph_name.cloned();
                    transitive_closure(Some(Ok(end.clone())), move |e| {
                        eval.eval_to_in_graph(&p, &e, graph_name2.as_ref())
                    })
                })
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                let graph_name2 = graph_name.cloned();
                Box::new(transitive_closure(
                    self.eval_to_in_graph(&p, end, graph_name),
                    move |e| eval.eval_to_in_graph(&p, &e, graph_name2.as_ref()),
                ))
            }
            PropertyPath::ZeroOrOne(p) => {
                self.run_if_term_reaches_itself_in_graph(end, graph_name, || {
                    hash_deduplicate(
                        once(Ok(end.clone())).chain(self.eval_to_in_graph(p, end, graph_name)),
                    )
                })
            }
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(None, None, Some(end), Some(graph_name))
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok(t.subject))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn eval_to_in_unknown_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        end: &D::InternalTerm,
    ) -> Box<
        dyn Iterator<
                Item = Result<(D::InternalTerm, Option<D::InternalTerm>), QueryEvaluationError>,
            > + 'a,
    > {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(None, Some(p), Some(end), None)
                    .map(|t| {
                        let t = t?;
                        Ok((t.subject, t.graph_name))
                    }),
            ),
            PropertyPath::Reverse(p) => self.eval_from_in_unknown_graph(p, end),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let a = Rc::clone(a);
                Box::new(self.eval_to_in_unknown_graph(b, end).flat_map_ok(
                    move |(middle, graph_name)| {
                        eval.eval_to_in_graph(&a, &middle, graph_name.as_ref())
                            .map(move |start| Ok((start?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_to_in_unknown_graph(a, end)
                    .chain(self.eval_to_in_unknown_graph(b, end)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                let end2 = end.clone();
                let eval = self.clone();
                let p = Rc::clone(p);
                self.run_in_graphs_where_term_reaches_itself(end, move |graph_name| {
                    let eval = eval.clone();
                    let p = Rc::clone(&p);
                    let graph_name2 = graph_name.clone();
                    transitive_closure(Some(Ok(end2.clone())), move |e| {
                        eval.eval_to_in_graph(&p, &e, graph_name2.as_ref())
                    })
                    .map(move |e| Ok((e?, graph_name.clone())))
                })
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                Box::new(transitive_closure(
                    self.eval_to_in_unknown_graph(&p, end),
                    move |(e, graph_name)| {
                        eval.eval_to_in_graph(&p, &e, graph_name.as_ref())
                            .map(move |e| Ok((e?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::ZeroOrOne(p) => {
                let eval = self.clone();
                let end2 = end.clone();
                let p = Rc::clone(p);
                self.run_in_graphs_where_term_reaches_itself(end, move |graph_name| {
                    hash_deduplicate(once(Ok(end2.clone())).chain(eval.eval_to_in_graph(
                        &p,
                        &end2,
                        graph_name.as_ref(),
                    )))
                    .map(move |e| Ok((e?, graph_name.clone())))
                })
            }
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(None, None, Some(end), None)
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok((t.subject, t.graph_name)))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn eval_open_in_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
        graph_name: Option<&D::InternalTerm>,
    ) -> Box<
        dyn Iterator<Item = Result<(D::InternalTerm, D::InternalTerm), QueryEvaluationError>> + 'a,
    > {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(None, Some(p), None, Some(graph_name))
                    .map(|t| {
                        let t = t?;
                        Ok((t.subject, t.object))
                    }),
            ),
            PropertyPath::Reverse(p) => Box::new(
                self.eval_open_in_graph(p, graph_name)
                    .map(|t| t.map(|(s, o)| (o, s))),
            ),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let b = Rc::clone(b);
                let graph_name2 = graph_name.cloned();
                Box::new(self.eval_open_in_graph(a, graph_name).flat_map_ok(
                    move |(start, middle)| {
                        eval.eval_from_in_graph(&b, &middle, graph_name2.as_ref())
                            .map(move |end| Ok((start.clone(), end?)))
                    },
                ))
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_open_in_graph(a, graph_name)
                    .chain(self.eval_open_in_graph(b, graph_name)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                let graph_name2 = graph_name.cloned();
                Box::new(transitive_closure(
                    self.get_subject_or_object_identity_pairs_in_graph(graph_name),
                    move |(start, middle)| {
                        eval.eval_from_in_graph(&p, &middle, graph_name2.as_ref())
                            .map(move |end| Ok((start.clone(), end?)))
                    },
                ))
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                let graph_name2 = graph_name.cloned();
                Box::new(transitive_closure(
                    self.eval_open_in_graph(&p, graph_name),
                    move |(start, middle)| {
                        eval.eval_from_in_graph(&p, &middle, graph_name2.as_ref())
                            .map(move |end| Ok((start.clone(), end?)))
                    },
                ))
            }
            PropertyPath::ZeroOrOne(p) => Box::new(hash_deduplicate(
                self.get_subject_or_object_identity_pairs_in_graph(graph_name)
                    .chain(self.eval_open_in_graph(p, graph_name)),
            )),
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(None, None, None, Some(graph_name))
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok((t.subject, t.object)))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn eval_open_in_unknown_graph(
        &self,
        path: &PropertyPath<D::InternalTerm>,
    ) -> Box<
        dyn Iterator<
                Item = Result<
                    (D::InternalTerm, D::InternalTerm, Option<D::InternalTerm>),
                    QueryEvaluationError,
                >,
            > + 'a,
    > {
        match path {
            PropertyPath::Path(p) => Box::new(
                self.dataset
                    .internal_quads_for_pattern(None, Some(p), None, None)
                    .map(|t| {
                        let t = t?;
                        Ok((t.subject, t.object, t.graph_name))
                    }),
            ),
            PropertyPath::Reverse(p) => Box::new(
                self.eval_open_in_unknown_graph(p)
                    .map(|t| t.map(|(s, o, g)| (o, s, g))),
            ),
            PropertyPath::Sequence(a, b) => {
                let eval = self.clone();
                let b = Rc::clone(b);
                Box::new(self.eval_open_in_unknown_graph(a).flat_map_ok(
                    move |(start, middle, graph_name)| {
                        eval.eval_from_in_graph(&b, &middle, graph_name.as_ref())
                            .map(move |end| Ok((start.clone(), end?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::Alternative(a, b) => Box::new(hash_deduplicate(
                self.eval_open_in_unknown_graph(a)
                    .chain(self.eval_open_in_unknown_graph(b)),
            )),
            PropertyPath::ZeroOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                Box::new(transitive_closure(
                    self.get_subject_or_object_identity_pairs_in_dataset(),
                    move |(start, middle, graph_name)| {
                        eval.eval_from_in_graph(&p, &middle, graph_name.as_ref())
                            .map(move |end| Ok((start.clone(), end?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::OneOrMore(p) => {
                let eval = self.clone();
                let p = Rc::clone(p);
                Box::new(transitive_closure(
                    self.eval_open_in_unknown_graph(&p),
                    move |(start, middle, graph_name)| {
                        eval.eval_from_in_graph(&p, &middle, graph_name.as_ref())
                            .map(move |end| Ok((start.clone(), end?, graph_name.clone())))
                    },
                ))
            }
            PropertyPath::ZeroOrOne(p) => Box::new(hash_deduplicate(
                self.get_subject_or_object_identity_pairs_in_dataset()
                    .chain(self.eval_open_in_unknown_graph(p)),
            )),
            PropertyPath::NegatedPropertySet(ps) => {
                let ps = Rc::clone(ps);
                Box::new(
                    self.dataset
                        .internal_quads_for_pattern(None, None, None, None)
                        .filter_map(move |t| match t {
                            Ok(t) => {
                                if ps.contains(&t.predicate) {
                                    None
                                } else {
                                    Some(Ok((t.subject, t.object, t.graph_name)))
                                }
                            }
                            Err(e) => Some(Err(e)),
                        }),
                )
            }
        }
    }

    fn get_subject_or_object_identity_pairs_in_graph(
        &self,
        graph_name: Option<&D::InternalTerm>,
    ) -> impl Iterator<Item = Result<(D::InternalTerm, D::InternalTerm), QueryEvaluationError>>
    + use<'a, D> {
        self.dataset
            .internal_quads_for_pattern(None, None, None, Some(graph_name))
            .flat_map_ok(|t| {
                [
                    Ok((t.subject.clone(), t.subject)),
                    Ok((t.object.clone(), t.object)),
                ]
            })
    }

    fn get_subject_or_object_identity_pairs_in_dataset(
        &self,
    ) -> impl Iterator<
        Item = Result<
            (D::InternalTerm, D::InternalTerm, Option<D::InternalTerm>),
            QueryEvaluationError,
        >,
    > + use<'a, D> {
        self.dataset
            .internal_quads_for_pattern(None, None, None, None)
            .flat_map_ok(|t| {
                [
                    Ok((t.subject.clone(), t.subject, t.graph_name.clone())),
                    Ok((t.object.clone(), t.object, t.graph_name)),
                ]
            })
    }

    fn run_if_term_reaches_itself_in_graph<
        T: 'a,
        I: Iterator<Item = Result<T, QueryEvaluationError>> + 'a,
    >(
        &self,
        term: &D::InternalTerm,
        graph_name: Option<&D::InternalTerm>,
        f: impl FnOnce() -> I,
    ) -> Box<dyn Iterator<Item = Result<T, QueryEvaluationError>> + 'a> {
        match self.reaches_itself_in_graph(term, graph_name) {
            Ok(true) => Box::new(f()),
            Ok(false) => {
                Box::new(empty()) // Not in the database
            }
            Err(error) => Box::new(once(Err(error))),
        }
    }

    fn reaches_itself_in_graph(
        &self,
        term: &D::InternalTerm,
        graph_name: Option<&D::InternalTerm>,
    ) -> Result<bool, QueryEvaluationError> {
        if self.fixed_ends.contains(term) {
            // A graph that does not exist has no rows at all (SPARQL 1.1, 18.6).
            return graph_name.map_or(Ok(true), |graph| {
                self.dataset.contains_internal_graph_name(graph)
            });
        }
        Ok(self
            .dataset
            .internal_quads_for_pattern(Some(term), None, None, Some(graph_name))
            .next()
            .transpose()?
            .is_some()
            || self
                .dataset
                .internal_quads_for_pattern(None, None, Some(term), Some(graph_name))
                .next()
                .transpose()?
                .is_some())
    }

    fn run_in_graphs_where_term_reaches_itself<
        T: 'a,
        I: IntoIterator<Item = Result<T, QueryEvaluationError>> + 'a,
    >(
        &self,
        term: &D::InternalTerm,
        f: impl FnMut(Option<D::InternalTerm>) -> I + 'a,
    ) -> Box<dyn Iterator<Item = Result<T, QueryEvaluationError>> + 'a> {
        match self
            .graphs_where_term_reaches_itself(term)
            .collect::<Result<FxHashSet<_>, _>>()
        {
            Ok(graph_names) => Box::new(graph_names.into_iter().flat_map(f)),
            Err(error) => Box::new(once(Err(error))),
        }
    }

    fn graphs_where_term_reaches_itself(
        &self,
        term: &D::InternalTerm,
    ) -> Box<dyn Iterator<Item = Result<Option<D::InternalTerm>, QueryEvaluationError>> + 'a> {
        if self.fixed_ends.contains(term) {
            return Box::new(
                self.dataset
                    .internal_named_graphs()
                    .map(|name| name.map(Some)),
            );
        }
        Box::new(
            self.dataset
                .internal_quads_for_pattern(Some(term), None, None, None)
                .chain(
                    self.dataset
                        .internal_quads_for_pattern(None, None, Some(term), None),
                )
                .map(|q| Ok(q?.graph_name)),
        )
    }
}

impl<'a, D: QueryableDataset<'a>> Clone for PathEvaluator<'a, D> {
    fn clone(&self) -> Self {
        Self {
            dataset: self.dataset.clone(),
            fixed_ends: Rc::clone(&self.fixed_ends),
        }
    }
}

struct CartesianProductJoinIterator<'a, T> {
    probe_iter: Peekable<InternalTuplesIterator<'a, T>>,
    built: Vec<InternalTuple<T>>,
    buffered_results: Vec<Result<InternalTuple<T>, QueryEvaluationError>>,
    rdflib_globals: Option<InternalTuple<T>>,
}

impl<T: Clone + Eq> Iterator for CartesianProductJoinIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(result) = self.buffered_results.pop() {
                return Some(result);
            }
            let probe_tuple = match self.probe_iter.next()? {
                Ok(probe_tuple) => probe_tuple,
                Err(error) => return Some(Err(error)),
            };
            for built_tuple in &self.built {
                let result = if let Some(globals) = &self.rdflib_globals {
                    probe_tuple.combine_with_rdflib(built_tuple, globals)
                } else {
                    probe_tuple.combine_with(built_tuple)
                };
                if let Some(result_tuple) = result {
                    self.buffered_results.push(Ok(result_tuple))
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let (min, max) = self.probe_iter.size_hint();
        (
            min.saturating_mul(self.built.len()),
            max.map(|v| v.saturating_mul(self.built.len())),
        )
    }
}

struct HashJoinIterator<'a, T> {
    probe_iter: Peekable<InternalTuplesIterator<'a, T>>,
    built: InternalTupleSet<T>,
    buffered_results: Vec<Result<InternalTuple<T>, QueryEvaluationError>>,
}

impl<T: Clone + Eq + Hash> Iterator for HashJoinIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(result) = self.buffered_results.pop() {
                return Some(result);
            }
            let probe_tuple = match self.probe_iter.next()? {
                Ok(probe_tuple) => probe_tuple,
                Err(error) => return Some(Err(error)),
            };
            self.buffered_results.extend(
                self.built
                    .get(&probe_tuple)
                    .iter()
                    .filter_map(|built_tuple| probe_tuple.combine_with(built_tuple).map(Ok)),
            )
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (
            0,
            self.probe_iter
                .size_hint()
                .1
                .map(|v| v.saturating_mul(self.built.len())),
        )
    }
}

struct HashLeftJoinIterator<'a, T> {
    left_iter: InternalTuplesIterator<'a, T>,
    right: InternalTupleSet<T>,
    buffered_results: Vec<Result<InternalTuple<T>, QueryEvaluationError>>,
    expression: Rc<dyn Fn(&InternalTuple<T>) -> Option<bool> + 'a>,
}

impl<T: Clone + Eq + Hash> Iterator for HashLeftJoinIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(result) = self.buffered_results.pop() {
                return Some(result);
            }
            let left_tuple = match self.left_iter.next()? {
                Ok(left_tuple) => left_tuple,
                Err(error) => return Some(Err(error)),
            };
            self.buffered_results.extend(
                self.right
                    .get(&left_tuple)
                    .iter()
                    .filter_map(|right_tuple| left_tuple.combine_with(right_tuple))
                    .filter(|tuple| (self.expression)(tuple).unwrap_or(false))
                    .map(Ok),
            );
            if self.buffered_results.is_empty() {
                // We have not manage to join with anything
                return Some(Ok(left_tuple));
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (
            0,
            self.left_iter
                .size_hint()
                .1
                .map(|v| v.saturating_mul(self.right.len())),
        )
    }
}

#[cfg(feature = "sep-0006")]
struct ForLoopLeftJoinIterator<'a, T> {
    right_evaluator: InternalTupleEvaluator<'a, T>,
    left_iter: InternalTuplesIterator<'a, T>,
    current_right: InternalTuplesIterator<'a, T>,
    left_tuple_to_yield: Option<InternalTuple<T>>,
}

#[cfg(feature = "sep-0006")]
impl<T: Clone> Iterator for ForLoopLeftJoinIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(tuple) = self.current_right.next() {
                if tuple.is_ok() {
                    // No need to yield left, we have a tuple combined with right
                    self.left_tuple_to_yield = None;
                }
                return Some(tuple);
            }
            if let Some(left_tuple) = self.left_tuple_to_yield.take() {
                return Some(Ok(left_tuple));
            }
            let left_tuple = match self.left_iter.next()? {
                Ok(left_tuple) => left_tuple,
                Err(error) => return Some(Err(error)),
            };
            self.current_right = (self.right_evaluator)(left_tuple.clone());
            self.left_tuple_to_yield = Some(left_tuple);
        }
    }
}

/// RDFLib OPTIONAL streams correlated right rows and retries a failed match
/// with the original left-pattern variable scope. No result relation is copied.
struct RdfLibLeftJoinIterator<'a, T> {
    right_evaluator: InternalTupleEvaluator<'a, T>,
    expression: Rc<dyn Fn(&InternalTuple<T>) -> Option<bool> + 'a>,
    left_iter: InternalTuplesIterator<'a, T>,
    current_right: InternalTuplesIterator<'a, T>,
    left: Option<InternalTuple<T>>,
    matched: bool,
    parent: InternalTuple<T>,
    globals: InternalTuple<T>,
    variables: Option<Rc<[usize]>>,
    /// While the nested group around it is evaluated alone, to check an outer row.
    wanted: Option<WantedValues<T>>,
}

impl<T: Clone> Iterator for RdfLibLeftJoinIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            for row in self.current_right.by_ref() {
                match row {
                    Err(error) => return Some(Err(error)),
                    Ok(mut row) if (self.expression)(&row).unwrap_or(false) => {
                        self.matched = true;
                        row.overwrite_from(self.left.as_ref().expect("active OPTIONAL left row"));
                        return Some(Ok(row));
                    }
                    Ok(_) => {}
                }
            }
            if let Some(left) = self.left.take()
                && !self.matched
            {
                if let Some(wanted) = &self.wanted {
                    let mut context = left.clone();
                    context.overwrite_from(&self.globals);
                    if wanted.finds_other(&context, &self.right_evaluator, &self.expression) {
                        continue;
                    }
                    return Some(Ok(left));
                }
                let Some(variables) = &self.variables else {
                    // RDFLib does not analyse the separately translated EXISTS
                    // graph. Its absent _vars scope skips the OPTIONAL retry.
                    return Some(Ok(left));
                };
                let mut remembered = InternalTuple::with_capacity(variables.len());
                for &key in variables.iter() {
                    if let Some(value) = left.get(key) {
                        remembered.set(key, value.clone());
                    }
                }
                // QueryContext.clone uses the parent context when remember()
                // produces an empty mapping; thaw then reinstates global bindings.
                if remembered.iter().all(|value| value.is_none()) {
                    remembered = self.parent.clone();
                }
                remembered.overwrite_from(&self.globals);
                let mut retry_matched = false;
                for row in (self.right_evaluator)(remembered) {
                    match row {
                        Err(error) => return Some(Err(error)),
                        Ok(row) if (self.expression)(&row).unwrap_or(false) => {
                            retry_matched = true;
                            break;
                        }
                        Ok(_) => {}
                    }
                }
                if !retry_matched {
                    return Some(Ok(left));
                }
            }
            let left = match self.left_iter.next()? {
                Ok(left) => left,
                Err(error) => return Some(Err(error)),
            };
            let mut context = left.clone();
            context.overwrite_from(&self.globals);
            if let Some(wanted) = &self.wanted {
                wanted.add_to(&mut context);
            }
            self.current_right = (self.right_evaluator)(context);
            self.left = Some(left);
            self.matched = false;
        }
    }
}

struct UnionIterator<'a, T> {
    plans: Vec<Rc<dyn Fn(InternalTuple<T>) -> InternalTuplesIterator<'a, T> + 'a>>,
    input: InternalTuple<T>,
    current_iterator: InternalTuplesIterator<'a, T>,
    current_plan: usize,
}

impl<T: Clone> Iterator for UnionIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(tuple) = self.current_iterator.next() {
                return Some(tuple);
            }
            if self.current_plan >= self.plans.len() {
                return None;
            }
            self.current_iterator = self.plans[self.current_plan](self.input.clone());
            self.current_plan += 1;
        }
    }
}

struct ConsecutiveDeduplication<'a, T> {
    inner: InternalTuplesIterator<'a, T>,
    current: Option<InternalTuple<T>>,
}

impl<T: Eq> Iterator for ConsecutiveDeduplication<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        // Basic idea. We buffer the previous result and we only emit it when we know the next one or it's the end
        loop {
            if let Some(next) = self.inner.next() {
                match next {
                    Ok(next) => match self.current.take() {
                        Some(current) if current != next => {
                            // We found a relevant value
                            self.current = Some(next);
                            return Some(Ok(current));
                        }
                        _ => {
                            //  We discard the value and move to the next one
                            self.current = Some(next);
                        }
                    },
                    Err(error) => return Some(Err(error)), // We swap but it's fine. It's an error.
                }
            } else {
                return self.current.take().map(Ok);
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let (min, max) = self.inner.size_hint();
        ((min != 0).into(), max)
    }
}

struct ConstructIterator<'a, D: QueryableDataset<'a>, P: ConstructProjection<'a, D>> {
    eval: SimpleEvaluator<'a, D>,
    projection: P,
    iter: InternalTuplesIterator<'a, D::InternalTerm>,
    template: Vec<TripleTemplate>,
    buffered_results: Vec<Result<P::Output, QueryEvaluationError>>,
    already_emitted_results: ConstructCache,
    // Bounded by three terms per retained result; cleared with the existing result cache.
    seen_terms: FxHashMap<D::InternalTerm, usize>,
    // Bounded by the CONSTRUCT template constants, never by result count.
    constant_ids: FxHashMap<Term, usize>,
    bnodes: Vec<BlankNode>,
}

impl<'a, D: QueryableDataset<'a>, P: ConstructProjection<'a, D>> ConstructIterator<'a, D, P> {
    fn fail(
        &mut self,
        error: QueryEvaluationError,
    ) -> Option<Result<P::Output, QueryEvaluationError>> {
        if P::PROPAGATE_EXTERNALIZATION_ERRORS {
            // Fail the inference stream once, including heads buffered earlier
            // in this solution. No further reads or externalization callbacks.
            self.iter = Box::new(empty());
            self.buffered_results.clear();
            self.bnodes.clear();
        }
        Some(Err(error))
    }
}

impl<'a, D: QueryableDataset<'a>, P: ConstructProjection<'a, D>> Iterator
    for ConstructIterator<'a, D, P>
{
    type Item = Result<P::Output, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(result) = self.buffered_results.pop() {
                return Some(result);
            }
            {
                let tuple = match self.iter.next()? {
                    Ok(tuple) => tuple,
                    Err(error) => return self.fail(error),
                };
                for template in &self.template {
                    let mut select = |selector| {
                        if P::PROPAGATE_EXTERNALIZATION_ERRORS {
                            get_internal_inference_template_value(
                                selector,
                                &tuple,
                                &mut self.bnodes,
                                &self.eval.dataset,
                            )
                        } else {
                            Ok(get_internal_triple_template_value(
                                selector,
                                &tuple,
                                &mut self.bnodes,
                                &self.eval.dataset,
                            ))
                        }
                    };
                    let internal_subject = match select(&template.subject) {
                        Ok(value) => value,
                        Err(error) => return self.fail(error),
                    };
                    let internal_predicate = match select(&template.predicate) {
                        Ok(value) => value,
                        Err(error) => return self.fail(error),
                    };
                    let internal_object = match select(&template.object) {
                        Ok(value) => value,
                        Err(error) => return self.fail(error),
                    };
                    let (Some(internal_subject), Some(internal_predicate), Some(internal_object)) =
                        (internal_subject, internal_predicate, internal_object)
                    else {
                        continue;
                    };
                    let key = [internal_subject, internal_predicate, internal_object];
                    if let (Some(&subject), Some(&predicate), Some(&object)) = (
                        key[0].id(&self.seen_terms, &self.constant_ids),
                        key[1].id(&self.seen_terms, &self.constant_ids),
                        key[2].id(&self.seen_terms, &self.constant_ids),
                    ) {
                        if self
                            .already_emitted_results
                            .contains(&[subject, predicate, object])
                        {
                            continue;
                        }
                    }
                    let triple = match self.projection.project_internal(&key, &self.eval.dataset) {
                        Ok(triple) => triple,
                        Err(error) => return self.fail(error),
                    };
                    if let Some(triple) = triple {
                        let new_triple = P::uncached(&triple) || {
                            let [subject, predicate, object] = P::terms(&triple);
                            let [subject_key, predicate_key, object_key] = key;
                            let subject = subject_key.assign_id(
                                subject,
                                &mut self.seen_terms,
                                &self.constant_ids,
                            );
                            let predicate = predicate_key.assign_id(
                                predicate,
                                &mut self.seen_terms,
                                &self.constant_ids,
                            );
                            let object = object_key.assign_id(
                                object,
                                &mut self.seen_terms,
                                &self.constant_ids,
                            );
                            self.already_emitted_results
                                .insert([subject, predicate, object])
                        };
                        if new_triple {
                            self.buffered_results.push(Ok(triple));
                            if self.already_emitted_results.len() > 1024 * 1024 {
                                // We don't want to have a too big memory impact
                                self.already_emitted_results.clear();
                                self.seen_terms.clear();
                                self.projection.clear();
                            }
                        }
                    }
                }
                self.bnodes.clear(); // We do not reuse blank nodes
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let (min, max) = self.iter.size_hint();
        (
            min.saturating_mul(self.template.len()),
            max.map(|v| v.saturating_mul(self.template.len())),
        )
    }
}

pub struct TripleTemplate {
    pub subject: TripleTemplateValue,
    pub predicate: TripleTemplateValue,
    pub object: TripleTemplateValue,
}

pub enum TripleTemplateValue {
    Constant(Term),
    BlankNode(usize),
    Variable(usize),
    #[cfg(feature = "sparql-12")]
    Triple(Box<TripleTemplate>),
}

impl TripleTemplateValue {
    #[cfg_attr(not(feature = "sparql-12"), expect(clippy::unnecessary_wraps))]
    fn from_term_or_variable(
        term_or_variable: &TermPattern,
        variables: &mut Vec<Variable>,
        bnodes: &mut Vec<BlankNode>,
    ) -> Option<Self> {
        Some(match term_or_variable {
            TermPattern::Variable(variable) => Self::Variable(encode_variable(variables, variable)),
            TermPattern::NamedNode(node) => Self::Constant(node.clone().into()),
            TermPattern::BlankNode(bnode) => Self::BlankNode(bnode_key(bnodes, bnode)),
            TermPattern::Literal(literal) => Self::Constant(literal.clone().into()),
            #[cfg(feature = "sparql-12")]
            TermPattern::Triple(triple) => {
                match (
                    Self::from_term_or_variable(&triple.subject, variables, bnodes)?,
                    Self::from_named_node_or_variable(&triple.predicate, variables),
                    Self::from_term_or_variable(&triple.object, variables, bnodes)?,
                ) {
                    (
                        Self::Constant(subject),
                        Self::Constant(predicate),
                        Self::Constant(object),
                    ) => Self::Constant(
                        Triple {
                            subject: subject.try_into().ok()?,
                            predicate: predicate.try_into().ok()?,
                            object,
                        }
                        .into(),
                    ),
                    (subject, predicate, object) => {
                        TripleTemplateValue::Triple(Box::new(TripleTemplate {
                            subject,
                            predicate,
                            object,
                        }))
                    }
                }
            }
        })
    }

    fn from_named_node_or_variable(
        named_node_or_variable: &NamedNodePattern,
        variables: &mut Vec<Variable>,
    ) -> TripleTemplateValue {
        match named_node_or_variable {
            NamedNodePattern::Variable(variable) => {
                Self::Variable(encode_variable(variables, variable))
            }
            NamedNodePattern::NamedNode(term) => Self::Constant(term.clone().into()),
        }
    }
}

/// A CONSTRUCT position before externalization. Internal IDs are query-owner scoped.
pub enum ConstructTerm<'t, T> {
    /// A term already present in this query's dataset or expression overlay.
    Internal(T),
    /// A borrowed immutable template constant.
    Constant(&'t Term),
    /// A freshly generated blank node or checked quoted triple.
    External(Term),
}

impl<T: Clone + Eq + Hash> ConstructTerm<'_, T> {
    fn id<'a>(
        &self,
        terms: &'a FxHashMap<T, usize>,
        constants: &'a FxHashMap<Term, usize>,
    ) -> Option<&'a usize> {
        match self {
            Self::Internal(term) => terms.get(term),
            Self::Constant(term) => constants.get(*term),
            Self::External(term) => constants.get(term),
        }
    }

    fn assign_id(
        self,
        external: TermRef<'_>,
        terms: &mut FxHashMap<T, usize>,
        constants: &FxHashMap<Term, usize>,
    ) -> usize {
        match self {
            Self::Internal(term) => {
                if let Some(&id) = terms.get(&term) {
                    return id;
                }
                let id = constants
                    .iter()
                    .find_map(|(constant, id)| (constant.as_ref() == external).then_some(*id))
                    .unwrap_or(constants.len() + terms.len());
                terms.insert(term, id);
                id
            }
            Self::Constant(term) => *constants
                .get(term)
                .expect("CONSTRUCT constant has an identity"),
            Self::External(_) => {
                unreachable!("generated blanks and quoted triples bypass result identity caching")
            }
        }
    }

    pub(crate) fn externalize_checked<'a, D: QueryableDataset<'a, InternalTerm = T>>(
        &self,
        dataset: &EvalDataset<'a, D>,
    ) -> Result<Term, QueryEvaluationError> {
        match self {
            Self::Internal(term) => dataset.externalize_term(term.clone()),
            Self::Constant(term) => Ok((*term).clone()),
            Self::External(term) => Ok(term.clone()),
        }
    }

    pub(crate) fn externalize<'a, D: QueryableDataset<'a, InternalTerm = T>>(
        &self,
        dataset: &EvalDataset<'a, D>,
    ) -> Option<Term> {
        match self {
            Self::Internal(term) => dataset.externalize_term(term.clone()).ok(),
            Self::Constant(term) => Some((*term).clone()),
            Self::External(term) => Some(term.clone()),
        }
    }
}

fn get_internal_triple_template_value<'a, 't, D: QueryableDataset<'a>>(
    selector: &'t TripleTemplateValue,
    tuple: &InternalTuple<D::InternalTerm>,
    bnodes: &mut Vec<BlankNode>,
    dataset: &EvalDataset<'a, D>,
) -> Option<ConstructTerm<'t, D::InternalTerm>> {
    match selector {
        TripleTemplateValue::Constant(term) => Some(ConstructTerm::Constant(term)),
        TripleTemplateValue::Variable(v) => tuple.get(*v).cloned().map(ConstructTerm::Internal),
        _ => {
            get_triple_template_value(selector, tuple, bnodes, dataset).map(ConstructTerm::External)
        }
    }
}

fn get_triple_template_value<'a, D: QueryableDataset<'a>>(
    selector: &TripleTemplateValue,
    tuple: &InternalTuple<D::InternalTerm>,
    bnodes: &mut Vec<BlankNode>,
    dataset: &EvalDataset<'a, D>,
) -> Option<Term> {
    inference_template::external(selector, tuple, bnodes, dataset)
        .ok()
        .flatten()
}

struct DescribeIterator<'a, D: QueryableDataset<'a>> {
    eval: SimpleEvaluator<'a, D>,
    tuples_to_describe: InternalTuplesIterator<'a, D::InternalTerm>,
    nodes_described: FxHashSet<D::InternalTerm>,
    nodes_to_describe: Vec<D::InternalTerm>,
    quads:
        Box<dyn Iterator<Item = Result<InternalQuad<D::InternalTerm>, QueryEvaluationError>> + 'a>,
}

impl<'a, D: QueryableDataset<'a>> Iterator for DescribeIterator<'a, D> {
    type Item = Result<Triple, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(quad) = self.quads.next() {
                let quad = match quad {
                    Ok(quad) => quad,
                    Err(error) => return Some(Err(error)),
                };
                // We yield the triple
                let subject = match self.eval.dataset.externalize_term(quad.subject) {
                    Ok(t) => t,
                    Err(e) => return Some(Err(e)),
                };
                let predicate = match self.eval.dataset.externalize_term(quad.predicate) {
                    Ok(t) => t,
                    Err(e) => return Some(Err(e)),
                };
                let object = match self.eval.dataset.externalize_term(quad.object.clone()) {
                    Ok(t) => t,
                    Err(e) => return Some(Err(e)),
                };
                // If there is a blank node object, we need to describe it too
                if object.is_blank_node() && self.nodes_described.insert(quad.object.clone()) {
                    self.nodes_to_describe.push(quad.object);
                }
                return Some(Ok(Triple {
                    subject: subject.try_into().ok()?,
                    predicate: predicate.try_into().ok()?,
                    object,
                }));
            }
            if let Some(node_to_describe) = self.nodes_to_describe.pop() {
                // We have a new node to describe
                self.quads = self.eval.dataset.internal_quads_for_pattern(
                    Some(&node_to_describe),
                    None,
                    None,
                    Some(None),
                );
            } else {
                let tuple = match self.tuples_to_describe.next()? {
                    Ok(tuple) => tuple,
                    Err(error) => return Some(Err(error)),
                };
                for node in tuple.into_iter().flatten() {
                    if self.nodes_described.insert(node.clone()) {
                        self.nodes_to_describe.push(node);
                    }
                }
            }
        }
    }
}

fn transitive_closure<T: Clone + Eq + Hash, E, NI: Iterator<Item = Result<T, E>>>(
    start: impl IntoIterator<Item = Result<T, E>>,
    mut next: impl FnMut(T) -> NI,
) -> impl Iterator<Item = Result<T, E>> {
    let mut errors = Vec::new();
    let mut todo = start
        .into_iter()
        .filter_map(|e| match e {
            Ok(e) => Some(e),
            Err(e) => {
                errors.push(e);
                None
            }
        })
        .collect::<Vec<_>>();
    let mut all = todo.iter().cloned().collect::<FxHashSet<_>>();
    while let Some(e) = todo.pop() {
        for e in next(e) {
            match e {
                Ok(e) => {
                    if all.insert(e.clone()) {
                        todo.push(e)
                    }
                }
                Err(e) => errors.push(e),
            }
        }
    }
    errors.into_iter().map(Err).chain(all.into_iter().map(Ok))
}

fn look_in_transitive_closure<T: Clone + Eq + Hash, E, NI: Iterator<Item = Result<T, E>>>(
    start: impl IntoIterator<Item = Result<T, E>>,
    mut next: impl FnMut(T) -> NI,
    target: &T,
) -> Result<bool, E> {
    let mut todo = start.into_iter().collect::<Result<Vec<_>, _>>()?;
    let mut all = todo.iter().cloned().collect::<FxHashSet<_>>();
    while let Some(e) = todo.pop() {
        if e == *target {
            return Ok(true);
        }
        for e in next(e) {
            let e = e?;
            if all.insert(e.clone()) {
                todo.push(e);
            }
        }
    }
    Ok(false)
}

fn hash_deduplicate<T: Eq + Hash + Clone, E>(
    iter: impl Iterator<Item = Result<T, E>>,
) -> impl Iterator<Item = Result<T, E>> {
    let mut already_seen = FxHashSet::with_capacity_and_hasher(iter.size_hint().0, FxBuildHasher);
    iter.filter(move |e| {
        if let Ok(e) = e {
            if already_seen.contains(e) {
                false
            } else {
                already_seen.insert(e.clone());
                true
            }
        } else {
            true
        }
    })
}

trait ResultIterator<T, E>: Iterator<Item = Result<T, E>> + Sized {
    fn flat_map_ok<O, F: FnMut(T) -> U, U: IntoIterator<Item = Result<O, E>>>(
        self,
        f: F,
    ) -> FlatMapOk<T, E, O, Self, F, U>;
}

impl<T, E, I: Iterator<Item = Result<T, E>> + Sized> ResultIterator<T, E> for I {
    #[inline]
    fn flat_map_ok<O, F: FnMut(T) -> U, U: IntoIterator<Item = Result<O, E>>>(
        self,
        f: F,
    ) -> FlatMapOk<T, E, O, Self, F, U> {
        FlatMapOk {
            inner: self,
            f,
            current: None,
        }
    }
}

struct FlatMapOk<
    T,
    E,
    O,
    I: Iterator<Item = Result<T, E>>,
    F: FnMut(T) -> U,
    U: IntoIterator<Item = Result<O, E>>,
> {
    inner: I,
    f: F,
    current: Option<U::IntoIter>,
}

impl<
    T,
    E,
    O,
    I: Iterator<Item = Result<T, E>>,
    F: FnMut(T) -> U,
    U: IntoIterator<Item = Result<O, E>>,
> Iterator for FlatMapOk<T, E, O, I, F, U>
{
    type Item = Result<O, E>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(current) = &mut self.current {
                if let Some(next) = current.next() {
                    return Some(next);
                }
            }
            self.current = None;
            match self.inner.next()? {
                Ok(e) => self.current = Some((self.f)(e).into_iter()),
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

enum ComparatorFunction<'a, T> {
    Asc(Rc<dyn Fn(&InternalTuple<T>) -> Option<ExpressionTerm> + 'a>),
    Desc(Rc<dyn Fn(&InternalTuple<T>) -> Option<ExpressionTerm> + 'a>),
}

struct InternalTupleSet<T> {
    key: Vec<usize>,
    map: FxHashMap<u64, Vec<InternalTuple<T>>>,
    len: usize,
}

impl<T> InternalTupleSet<T> {
    fn new(key: Vec<usize>) -> Self {
        Self {
            key,
            map: FxHashMap::default(),
            len: 0,
        }
    }

    fn len(&self) -> usize {
        self.len
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<T: Hash> InternalTupleSet<T> {
    fn insert(&mut self, tuple: InternalTuple<T>) {
        self.map
            .entry(self.tuple_key(&tuple))
            .or_default()
            .push(tuple);
        self.len += 1;
    }

    fn get(&self, tuple: &InternalTuple<T>) -> &[InternalTuple<T>] {
        self.map.get(&self.tuple_key(tuple)).map_or(&[], |v| v)
    }

    fn tuple_key(&self, tuple: &InternalTuple<T>) -> u64 {
        let mut hasher = FxHasher::default();
        for v in &self.key {
            if let Some(val) = tuple.get(*v) {
                val.hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}

impl<T: Hash> Extend<InternalTuple<T>> for InternalTupleSet<T> {
    fn extend<I: IntoIterator<Item = InternalTuple<T>>>(&mut self, iter: I) {
        let iter = iter.into_iter();
        if self.key.is_empty() {
            // Without a key all rows are together, so they need one lookup.
            let mut iter = iter.peekable();
            if iter.peek().is_some() {
                let rows = self.map.entry(FxHasher::default().finish()).or_default();
                let before = rows.len();
                rows.extend(iter);
                self.len += rows.len() - before;
            }
            return;
        }
        self.map.reserve(iter.size_hint().0);
        for tuple in iter {
            self.insert(tuple);
        }
    }
}

struct StatsIterator<'a, T> {
    inner: InternalTuplesIterator<'a, T>,
    stats: Rc<EvalNodeWithStats>,
}

impl<T> Iterator for StatsIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        let start = Timer::now();
        let result = self.inner.next();
        let duration = start.elapsed()?;
        self.stats.exec_duration.set(
            self.stats
                .exec_duration
                .get()
                .and_then(|d| d.checked_add(duration)),
        );
        if matches!(result, Some(Ok(_))) {
            self.stats.exec_count.set(self.stats.exec_count.get() + 1);
        }
        result
    }
}

pub struct EvalNodeWithStats {
    pub label: String,
    pub children: Vec<Rc<EvalNodeWithStats>>,
    pub exec_count: Cell<usize>,
    pub exec_duration: Cell<Option<DayTimeDuration>>,
}

impl EvalNodeWithStats {
    pub(crate) fn empty() -> Self {
        Self {
            label: String::new(),
            children: Vec::new(),
            exec_count: Cell::new(0),
            exec_duration: Cell::new(None),
        }
    }

    pub fn json_node(
        &self,
        serializer: &mut WriterJsonSerializer<impl io::Write>,
        with_stats: bool,
    ) -> io::Result<()> {
        serializer.serialize_event(JsonEvent::StartObject)?;
        serializer.serialize_event(JsonEvent::ObjectKey("name".into()))?;
        serializer.serialize_event(JsonEvent::String((&self.label).into()))?;
        if with_stats {
            serializer.serialize_event(JsonEvent::ObjectKey("number of results".into()))?;
            serializer
                .serialize_event(JsonEvent::Number(self.exec_count.get().to_string().into()))?;
            if let Some(duration) = self.exec_duration.get() {
                serializer.serialize_event(JsonEvent::ObjectKey("duration in seconds".into()))?;
                serializer
                    .serialize_event(JsonEvent::Number(duration.as_seconds().to_string().into()))?;
            }
        }
        serializer.serialize_event(JsonEvent::ObjectKey("children".into()))?;
        serializer.serialize_event(JsonEvent::StartArray)?;
        for child in &self.children {
            child.json_node(serializer, with_stats)?;
        }
        serializer.serialize_event(JsonEvent::EndArray)?;
        serializer.serialize_event(JsonEvent::EndObject)
    }
}

impl fmt::Debug for EvalNodeWithStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut obj = f.debug_struct("Node");
        obj.field("name", &self.label);
        if let Some(exec_duration) = self.exec_duration.get() {
            obj.field("number of results", &self.exec_count.get());
            obj.field(
                "duration in seconds",
                &f32::from(Float::from(exec_duration.as_seconds())),
            );
        }
        if !self.children.is_empty() {
            obj.field("children", &self.children);
        }
        obj.finish()
    }
}

fn eval_node_label(node: &GraphPattern) -> String {
    match node {
        GraphPattern::Distinct { .. } => "Distinct(Hash)".to_owned(),
        GraphPattern::Extend {
            expression,
            variable,
            ..
        } => format!(
            "Extend({} -> {variable})",
            FormattableExpression(expression)
        ),
        GraphPattern::RdfLibFilter { expression, .. } => {
            format!("Filter(RdfLib, {})", FormattableExpression(expression))
        }
        GraphPattern::Filter { expression, .. } => {
            format!("Filter({})", FormattableExpression(expression))
        }
        GraphPattern::Graph { graph_name } => format!("Graph({graph_name})"),
        GraphPattern::PerGraph { variable, .. } => format!("PerGraph({variable})"),
        GraphPattern::Group {
            variables,
            aggregates,
            ..
        } => {
            format!(
                "Aggregate({})",
                format_list(variables.iter().map(ToString::to_string).chain(
                    aggregates.iter().map(|(v, agg)| format!(
                        "{} -> {v}",
                        spargebra::algebra::AggregateExpression::from(agg)
                    ))
                ))
            )
        }
        GraphPattern::Join { algorithm, .. } => match algorithm {
            JoinAlgorithm::RdfLibIndependent => "Join(RdfLibIndependent)".to_owned(),
            JoinAlgorithm::RdfLibLazy { .. } => "Join(RdfLibLazy)".to_owned(),
            JoinAlgorithm::HashBuildLeftProbeRight { keys } => format!(
                "Join(HashBuildLeftProbeRight, keys = {})",
                format_list(keys)
            ),
        },
        #[cfg(feature = "sep-0006")]
        GraphPattern::Lateral { right, .. } => {
            if let GraphPattern::LeftJoin {
                left: nested_left,
                expression,
                ..
            } = right.as_ref()
            {
                if nested_left.is_empty_singleton() {
                    // We are in a ForLoopLeftJoin
                    return format!(
                        "ForLoopLeftJoin(expression = {})",
                        FormattableExpression(expression)
                    );
                }
            }
            "Lateral".to_owned()
        }
        GraphPattern::LeftJoin {
            algorithm,
            expression,
            ..
        } => match algorithm {
            LeftJoinAlgorithm::RdfLib { variables } => format!(
                "LeftJoin(RdfLib, retry variables = {}, expression = {})",
                variables
                    .as_ref()
                    .map(|variables| format_list(variables))
                    .unwrap_or_else(|| "unanalyzed".to_owned()),
                spargebra::algebra::Expression::from(expression)
            ),
            LeftJoinAlgorithm::HashBuildRightProbeLeft { keys } => format!(
                "LeftJoin(HashBuildRightProbeLeft, keys = {}, expression = {})",
                format_list(keys),
                FormattableExpression(expression)
            ),
        },
        GraphPattern::Minus { algorithm, .. } => match algorithm {
            MinusAlgorithm::HashBuildRightProbeLeft { keys } => format!(
                "AntiJoin(HashBuildRightProbeLeft, keys = {})",
                format_list(keys)
            ),
        },
        GraphPattern::OrderBy { expression, .. } => {
            format!(
                "Sort({})",
                format_list(expression.iter().map(FormattableOrderExpression))
            )
        }
        GraphPattern::Path {
            subject,
            path,
            object,
            graph_name,
        } => {
            if let Some(graph_name) = graph_name {
                format!("Path({subject} {path} {object} {graph_name})")
            } else {
                format!("Path({subject} {path} {object})")
            }
        }
        GraphPattern::Project { variables, .. } => {
            format!("Project({})", format_list(variables))
        }
        GraphPattern::QuadPattern {
            subject,
            predicate,
            object,
            graph_name,
        } => {
            if let Some(graph_name) = graph_name {
                format!("QuadPattern({subject} {predicate} {object} {graph_name})")
            } else {
                format!("QuadPattern({subject} {predicate} {object})")
            }
        }
        GraphPattern::Reduced { .. } => "Reduced".to_owned(),
        GraphPattern::Service { name, silent, .. } => {
            if *silent {
                format!("Service({name}, Silent)")
            } else {
                format!("Service({name})")
            }
        }
        GraphPattern::Slice { start, length, .. } => {
            if let Some(length) = length {
                format!("Slice(start = {start}, length = {length})")
            } else {
                format!("Slice(start = {start})")
            }
        }
        GraphPattern::Union { .. } => "Union".to_owned(),
        GraphPattern::Values {
            variables,
            bindings,
        } => {
            format!(
                "StaticBindings(({}), ({}))",
                format_list(variables),
                format_list(bindings.iter().map(|b| {
                    format!(
                        "({})",
                        format_list(b.iter().map(|t| {
                            t.as_ref()
                                .map_or_else(|| "UNDEF".into(), GroundTerm::to_string)
                        }))
                    )
                }))
            )
        }
    }
}

struct FormattableExpression<'a>(&'a Expression);

impl fmt::Display for FormattableExpression<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if spargebra::algebra::Expression::from(self.0).fmt(f).is_err() {
            f.write_char('?')?;
        }
        Ok(())
    }
}

struct FormattableOrderExpression<'a>(&'a OrderExpression);

impl fmt::Display for FormattableOrderExpression<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            OrderExpression::Asc(expression) => {
                write!(f, "ASC({})", FormattableExpression(expression))
            }
            OrderExpression::Desc(expression) => {
                write!(f, "DESC({})", FormattableExpression(expression))
            }
        }
    }
}

fn format_list<T: ToString>(values: impl IntoIterator<Item = T>) -> String {
    values
        .into_iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

pub struct Timer {
    start: DateTime,
}

impl Timer {
    pub fn now() -> Self {
        Self {
            start: DateTime::now(),
        }
    }

    pub fn elapsed(&self) -> Option<DayTimeDuration> {
        DateTime::now().checked_sub(self.start)
    }
}

/// Reads the clock only for an explanation; plain execution reports no planning time.
pub struct PlanningClock(Option<Timer>);

impl PlanningClock {
    pub fn start(explain: bool) -> Self {
        Self(explain.then(Timer::now))
    }

    pub fn elapsed(&self) -> Option<DayTimeDuration> {
        self.0.as_ref().and_then(Timer::elapsed)
    }
}

/// A token that can be used to mark something as canceled.
///
/// To cancel run [`CancellationToken::cancel`] and to check if the token is canceled run [`CancellationToken::is_cancelled`].
#[derive(Clone, Default)]
pub struct CancellationToken {
    value: Arc<AtomicBool>,
}

impl CancellationToken {
    #[inline]
    pub fn new() -> Self {
        Self {
            value: Arc::new(AtomicBool::new(false)),
        }
    }

    #[inline]
    pub fn cancel(&self) {
        self.value.store(true, atomic::Ordering::Relaxed);
    }

    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.value.load(atomic::Ordering::Relaxed)
    }

    fn ensure_alive(&self) -> Result<(), QueryEvaluationError> {
        if self.is_cancelled() {
            Err(QueryEvaluationError::Cancelled)
        } else {
            Ok(())
        }
    }
}
