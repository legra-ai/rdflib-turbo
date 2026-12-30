use std::collections::{HashMap, HashSet};

use oxigraph::model::*;
use oxigraph::sparql::QueryResults;

use crate::compile::{CompiledShapes, Shape, Target};
use crate::constraints::Constraint;
use crate::functions::Functions;
use crate::graph::*;
use crate::graph_write::GraphWrite;
use crate::path::Path;
use crate::{Error, GraphRead, Result, UnionGraph};
use results::Results;

#[cfg(test)]
#[path = "execute_tests.rs"]
mod coverage_tests;

#[cfg(test)]
#[path = "node_message_tests.rs"]
mod node_message_tests;

#[cfg(test)]
mod report_message_tests;

#[cfg(test)]
mod result_sink_tests;

#[cfg(test)]
mod default_prefix_message_tests;

#[cfg(test)]
#[path = "node_kind_message_tests.rs"]
mod node_kind_message_tests;

#[derive(Clone, Debug)]
pub struct Options {
    pub iterate_rules: bool,
    pub max_rule_iterations: usize,
    pub max_validation_depth: usize,
    pub allow_infos: bool,
    pub allow_warnings: bool,
    pub abort_on_first: bool,
    pub focus_nodes: Vec<Term>,
    pub use_shapes: Vec<Term>,
    pub namespaces: Vec<(String, String)>,
    pub comparison: crate::CoreComparisonPolicy,
    /// Host callbacks for registered extensions; `None` keeps validation native.
    pub extensions: Option<crate::Extensions>,
    /// Functions of the host program that the SPARQL of the shapes calls.
    pub registered: Option<crate::RegisteredFunctions>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            iterate_rules: false,
            max_rule_iterations: 100,
            max_validation_depth: 15,
            allow_infos: false,
            allow_warnings: false,
            abort_on_first: false,
            focus_nodes: Vec::new(),
            use_shapes: Vec::new(),
            namespaces: Vec::new(),
            comparison: crate::CoreComparisonPolicy::default(),
            extensions: None,
            registered: None,
        }
    }
}

pub struct ValidationReport {
    pub conforms: bool,
    pub graph: Dataset,
    pub text: String,
    pub recursion_warnings: Vec<String>,
    /// Direct SH.value occurrences keyed by generated result subject.
    pub boolean_values: Vec<(Term, crate::ReportTermRole, crate::BooleanObservation)>,
    /// What each rule says about literals. The report uses it, but no expanded graph has it.
    pub left_out: Vec<crate::LeftOutFacts>,
}

/// A validation report and only the rules that would be newly inserted.
pub struct ValidationOutcome {
    pub report: ValidationReport,
    pub additions: Dataset,
}

pub struct RuleExpansion {
    pub graph: Dataset,
    pub recursion_warnings: Vec<String>,
    /// What each rule says about literals, which `graph` cannot have.
    pub left_out: Vec<crate::LeftOutFacts>,
}

#[derive(Clone, Copy)]
struct EvaluationStep {
    shape: usize,
    component: &'static str,
}

struct Evaluation {
    strict_recursion: bool,
    allowed_severities: (bool, bool),
    path_values: traversal_cache::PathValues,
    memberships: traversal_cache::BoundedCache<(Term, Term), bool>,
    class_memberships: class_membership::ClassMemberships,
    class_targets: traversal_cache::BoundedCache<Term, HashSet<Term>>,
    closures: path_closure::ClosureMemos,
    functions: Functions,
    path: Vec<EvaluationStep>,
    max_depth: usize,
    warnings: Vec<String>,
    batch: Option<EvaluationBatch>,
    comparison: crate::CoreComparisonPolicy,
    extensions: Option<extension::Active>,
    // None preserves complete evaluation; Some carries allowed severity policy.
    abort: Option<(bool, bool)>,
}

#[derive(Clone, Copy)]
struct EvaluationBatch {
    shape: usize,
    depth: usize,
    has_values: bool,
}

enum DataDescription {
    Expanded,
    Identity,
}

struct Violation {
    shape: usize,
    focus: Term,
    component: NamedNode,
    message: String,
    value: Option<Term>,
    path: Option<Term>,
    details: Vec<Violation>,
    data_description: DataDescription,
    source_constraint: Option<Term>,
    messages: Option<Vec<Term>>,
    comparison: Option<ComparisonMessage>,
    observed_terms: Option<Box<ReportTerms>>,
    /// A host constraint's own description of this result.
    extension_text: Option<Box<str>>,
}

struct ReportTerm {
    observation: Option<crate::BooleanObservation>,
    presentation: Option<String>,
}
struct ReportTerms {
    focus: Option<ReportTerm>,
    value: Option<ReportTerm>,
}

#[derive(Clone)]
enum ComparisonMessage {
    Range {
        operator: crate::ComparisonOperator,
        bound: Term,
    },
    PropertyPair {
        operator: crate::ComparisonOperator,
        predicate: NamedNode,
    },
}

impl Violation {
    fn printed_path(&self) -> Option<&Term> {
        let path = self.path.as_ref()?;
        // Reference report text tests identifier truthiness, while its RDF
        // report still retains the actual empty URI/blank resultPath term.
        match path {
            Term::NamedNode(node) if node.as_str().is_empty() => None,
            Term::BlankNode(node) if node.as_str().is_empty() => None,
            _ => Some(path),
        }
    }

    fn new(
        shape: usize,
        definition: &Shape,
        focus: &Term,
        component: &str,
        value: Option<&Term>,
    ) -> Self {
        Self {
            shape,
            focus: focus.clone(),
            component: iri(SH, component),
            message: String::new(),
            value: value.cloned(),
            path: definition.path_node.clone(),
            details: Vec::new(),
            data_description: DataDescription::Expanded,
            source_constraint: None,
            messages: None,
            comparison: None,
            observed_terms: None,
            extension_text: None,
        }
    }

    fn with_observations(
        mut self,
        focus: Option<&crate::BooleanObservation>,
        value: Option<&crate::BooleanObservation>,
    ) -> Result<Self> {
        let present = |observation: &crate::BooleanObservation, role| -> Result<ReportTerm> {
            // This event belongs to this occurrence, including discarded child
            // reports. The retained owner/token remains a separate codec authority.
            let presentation = observation.present(role)?;
            Ok(ReportTerm {
                observation: observation.for_report()?,
                presentation,
            })
        };
        let focus = focus
            .map(|o| present(o, crate::ReportTermRole::Focus))
            .transpose()?;
        let value = value
            .map(|o| present(o, crate::ReportTermRole::Value))
            .transpose()?;
        if focus.is_some() || value.is_some() {
            self.observed_terms = Some(Box::new(ReportTerms { focus, value }));
        }
        Ok(self)
    }

    fn with_comparison(mut self, comparison: ComparisonMessage) -> Self {
        self.comparison = Some(comparison);
        self
    }
}

mod backend;
mod class_membership;
mod constraint_advanced;
mod constraint_list;
mod constraint_relational;
mod constraint_scalar;
mod constraint_unique;
mod constraints;
mod data_list;
mod description_log;
mod evaluation;
mod extension;
#[cfg(test)]
mod generic_message_tests;
#[cfg(test)]
mod language_case_tests;
mod path_closure;
#[cfg(test)]
mod path_closure_tests;
mod report;
mod report_generic;
mod report_namespaces;
mod results;
mod rules;
#[cfg(test)]
#[path = "sparql_report_tests.rs"]
mod sparql_report_tests;
mod targets;
mod traversal_cache;
mod validation;

#[cfg(test)]
use evaluation::is_instance;

#[cfg(test)]
mod union_tests;

#[cfg(test)]
mod traversal_tests;

#[cfg(test)]
#[path = "execute_borrowed_tests.rs"]
mod borrowed_tests;

#[cfg(test)]
#[path = "language_message_tests.rs"]
mod language_message_tests;
