//! Bounded reuse of data-independent algebra with initial bindings in the key.

use oxrdf::Variable;
use spargebra::algebra::GraphPattern as ParsedPattern;
use sparopt::{Optimizer, algebra::GraphPattern};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

const CAPACITY: usize = 128;

struct PlanCache {
    capacity: usize,
    entries: VecDeque<(ParsedPattern, Vec<Variable>, Arc<GraphPattern>, SpelledTags)>,
}

/// The text of a pattern with language tags. Patterns that differ only in the case of a
/// tag are equal, but a plan returns its constants, so it serves one spelling only.
struct SpelledTags(Option<String>);

impl SpelledTags {
    fn new(pattern: &ParsedPattern) -> Self {
        let text = pattern.to_string();
        // Every language tag follows an "@". Another "@" costs only a comparison.
        Self(text.contains('@').then_some(text))
    }

    /// Whether an equal pattern spells its language tags in the same way.
    fn same_in(&self, pattern: &ParsedPattern) -> bool {
        self.0
            .as_ref()
            .is_none_or(|text| *text == pattern.to_string())
    }
}

pub(super) fn prepare(pattern: &ParsedPattern, variables: Vec<Variable>) -> Arc<GraphPattern> {
    static CACHE: OnceLock<Mutex<PlanCache>> = OnceLock::new();
    CACHE
        .get_or_init(|| Mutex::new(PlanCache::new(CAPACITY)))
        .lock()
        .expect("SPARQL plan cache poisoned")
        .prepare(pattern, variables)
}

impl PlanCache {
    fn new(capacity: usize) -> Self {
        assert!(
            capacity > 0,
            "SPARQL plan cache must have positive capacity"
        );
        Self {
            capacity,
            entries: VecDeque::new(),
        }
    }

    fn prepare(
        &mut self,
        pattern: &ParsedPattern,
        mut variables: Vec<Variable>,
    ) -> Arc<GraphPattern> {
        variables.sort_unstable();
        variables.dedup();
        if let Some(index) = self
            .entries
            .iter()
            .position(|(parsed, bound, _, tags)| {
                parsed == pattern && bound == &variables && tags.same_in(pattern)
            })
        {
            let entry = self.entries.remove(index).expect("cached plan exists");
            let result = entry.2.clone();
            self.entries.push_back(entry);
            return result;
        }
        let plan = Arc::new(Optimizer::optimize_graph_pattern_with_bound_variables(
            GraphPattern::from(pattern),
            variables.iter().cloned(),
        ));
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((
            pattern.clone(),
            variables,
            plan.clone(),
            SpelledTags::new(pattern),
        ));
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spargebra::{Query, SparqlParser};

    fn pattern(text: &str) -> ParsedPattern {
        let Query::Select { pattern, .. } = SparqlParser::new().parse_query(text).unwrap() else {
            panic!("expected SELECT")
        };
        pattern
    }

    #[test]
    fn reuses_algebra_but_distinguishes_initial_bindings_and_query_content() {
        let mut cache = PlanCache::new(2);
        let pattern = pattern("SELECT ?this ?x WHERE { FILTER(BOUND(?this)) BIND(?this AS ?x) }");
        let this = Variable::new("this").unwrap();
        let x = Variable::new("x").unwrap();
        let first = cache.prepare(&pattern, vec![this.clone(), x.clone()]);
        let repeated = cache.prepare(&pattern, vec![x, this.clone()]);
        assert!(Arc::ptr_eq(&first, &repeated));
        let unbound = cache.prepare(&pattern, vec![]);
        assert!(!Arc::ptr_eq(&first, &unbound));
        assert_ne!(first, unbound);
        assert!(Arc::ptr_eq(&unbound, &cache.prepare(&pattern, vec![])));
    }

    /// The variables that MINUS does not count as shared.
    fn unshared(plan: &GraphPattern) -> &[Variable] {
        match plan {
            GraphPattern::Minus { unshared, .. } => unshared,
            GraphPattern::Project { inner, .. }
            | GraphPattern::Filter { inner, .. }
            | GraphPattern::Extend { inner, .. } => unshared(inner),
            GraphPattern::Join { left, .. } => unshared(left),
            other => panic!("no MINUS in {other:?}"),
        }
    }

    #[test]
    fn a_plan_keeps_what_minus_does_not_share_and_is_not_reused_without_it() {
        let mut cache = PlanCache::new(4);
        let this = Variable::new("this").unwrap();
        for text in [
            "SELECT ?s WHERE { ?s <urn:p> ?this MINUS { ?t <urn:q> ?this } }",
            "SELECT ?s WHERE { ?s <urn:p> ?this ; <urn:r> ?x MINUS { ?s <urn:q> ?this } FILTER (?x > 1) }",
        ] {
            let shared = pattern(text);
            let mut other = shared.clone();
            fn mark(pattern: &mut ParsedPattern, variable: &Variable) {
                match pattern {
                    ParsedPattern::Minus { unshared, .. } => unshared.push(variable.clone()),
                    ParsedPattern::Project { inner, .. } | ParsedPattern::Filter { inner, .. } => {
                        mark(inner, variable);
                    }
                    other => panic!("no MINUS in {other:?}"),
                }
            }
            mark(&mut other, &this);
            let first = cache.prepare(&shared, vec![this.clone()]);
            let second = cache.prepare(&other, vec![this.clone()]);
            assert!(unshared(&first).is_empty(), "{text}");
            assert_eq!(unshared(&second), [this.clone()], "{text}");
            assert!(Arc::ptr_eq(
                &first,
                &cache.prepare(&shared, vec![this.clone()])
            ));
            assert!(Arc::ptr_eq(
                &second,
                &cache.prepare(&other, vec![this.clone()])
            ));
        }
    }

    #[test]
    fn plans_keep_the_spelling_of_language_tags() {
        let mut cache = PlanCache::new(2);
        let lower = pattern("SELECT ?x WHERE { BIND(\"a\"@en AS ?x) }");
        let upper = pattern("SELECT ?x WHERE { BIND(\"a\"@EN AS ?x) }");
        assert_eq!(lower, upper);
        let first = cache.prepare(&lower, vec![]);
        let second = cache.prepare(&upper, vec![]);
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(format!("{second:?}").contains("\"EN\""));
        assert!(Arc::ptr_eq(&second, &cache.prepare(&upper, vec![])));
    }

    #[test]
    fn cache_is_bounded_and_evicts_least_recently_used_plans() {
        let mut cache = PlanCache::new(2);
        let a = pattern("SELECT ?s WHERE { ?s <urn:a> ?o }");
        let b = pattern("SELECT ?s WHERE { ?s <urn:b> ?o }");
        let c = pattern("SELECT ?s WHERE { ?s <urn:c> ?o }");
        let first = cache.prepare(&a, vec![]);
        let second = cache.prepare(&b, vec![]);
        assert!(Arc::ptr_eq(&first, &cache.prepare(&a, vec![])));
        cache.prepare(&c, vec![]);
        assert!(!Arc::ptr_eq(&second, &cache.prepare(&b, vec![])));
    }
}
