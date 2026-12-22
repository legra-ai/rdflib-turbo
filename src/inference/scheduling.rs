//! Runs each catalogue clause against what the previous round added.
//!
//! The first round evaluates complete queries. Later rounds join flat clauses
//! from the added statements; clauses over virtual relations, such as list
//! membership, still run in full when a predicate they read changed.
use std::collections::HashMap;

use oxigraph::model::{NamedNode, TermRef};
use oxigraph::sparql::PreparedSparqlQuery;

use super::delta_rules::{AddedStatements, DeltaRule};
use super::pending::Additions;
use super::shared::CompiledRule;
use super::{Graph, Pending, apply_rules};
use crate::{Error, Result};

struct Clause {
    query: PreparedSparqlQuery,
    delta: Option<DeltaRule>,
    reads: u64,
    wildcard: bool,
}

pub(super) struct Schedule {
    clauses: Vec<Clause>,
    predicates: HashMap<NamedNode, u64>,
    dirty: u64,
    /// The previous round's publications; none before the first round.
    additions: Option<Additions>,
}

impl Schedule {
    pub(super) fn for_mode(mode: &str) -> Result<Self> {
        // bounded: only constant predicates in the fixed compiled catalogue.
        let mut predicates = HashMap::new();
        // bounded: exactly one descriptor per fixed compiled catalogue clause.
        let mut clauses = Vec::new();
        for rule in CompiledRule::compiled_for_mode(mode)? {
            let (query, dependencies, delta) = rule.into_parts();
            let mut reads = 0;
            for predicate in dependencies.constants {
                let count = predicates.len();
                let bit = if let Some(bit) = predicates.get(&predicate) {
                    *bit
                } else {
                    let bit = 1u64.checked_shl(count as u32).ok_or_else(|| {
                        Error::Unsupported("Inference predicate schedule exceeds 64 slots".into())
                    })?;
                    predicates.insert(predicate, bit);
                    bit
                };
                reads |= bit;
            }
            clauses.push(Clause {
                query,
                delta,
                reads,
                wildcard: dependencies.wildcard,
            });
        }
        Ok(Self {
            clauses,
            predicates,
            dirty: 0,
            additions: None,
        })
    }

    /// What the previous round added, or nothing before the first round.
    pub(super) fn added(&self, data: &impl Graph) -> Result<Option<AddedStatements<'_>>> {
        self.additions
            .as_ref()
            .map(|additions| AddedStatements::new(data, additions))
            .transpose()
    }

    pub(super) fn apply(
        &self,
        data: &impl Graph,
        added: Option<&AddedStatements<'_>>,
        pending: &mut Pending,
    ) -> Result<()> {
        self.apply_inner(
            data,
            added,
            pending,
            #[cfg(all(test, feature = "allocation-profiling"))]
            0,
        )
    }

    #[cfg(all(test, feature = "allocation-profiling"))]
    pub(super) fn apply_traced(
        &self,
        data: &impl Graph,
        added: Option<&AddedStatements<'_>>,
        pending: &mut Pending,
        round: usize,
    ) -> Result<()> {
        self.apply_inner(data, added, pending, round)
    }

    fn apply_inner(
        &self,
        data: &impl Graph,
        added: Option<&AddedStatements<'_>>,
        pending: &mut Pending,
        #[cfg(all(test, feature = "allocation-profiling"))] round: usize,
    ) -> Result<()> {
        for (ordinal, clause) in self.clauses.iter().enumerate() {
            #[cfg(not(all(test, feature = "allocation-profiling")))]
            let _ = ordinal;
            if added.is_none() || clause.wildcard || clause.reads & self.dirty != 0 {
                #[cfg(all(test, feature = "allocation-profiling"))]
                crate::allocation_tests::trace::mark_clause(
                    "clause_before",
                    round,
                    ordinal,
                    pending.trace_counts(),
                );
                match (&clause.delta, added) {
                    (Some(rule), Some(added)) => rule.apply(data, added, pending)?,
                    _ => apply_rules(data, std::slice::from_ref(&clause.query), pending, false)?,
                }
                #[cfg(all(test, feature = "allocation-profiling"))]
                crate::allocation_tests::trace::mark_clause(
                    "clause_after",
                    round,
                    ordinal,
                    pending.trace_counts(),
                );
            }
        }
        Ok(())
    }

    /// Publish one complete round, whose statements the next round starts from.
    pub(super) fn publish(&mut self, data: &mut impl Graph, pending: Pending) -> Result<()> {
        // Release the finished round before the destination grows.
        self.additions = None;
        let additions = pending.into_additions();
        additions.publish(data)?;
        // Conservatively count destination-only publications too. Native
        // membership kernels still run every round and retain their wider view.
        self.dirty = additions.iter().fold(0, |dirty, added| {
            dirty | self.changed(added.quad().predicate)
        });
        self.additions = Some(additions);
        Ok(())
    }

    fn changed(&self, predicate: TermRef<'_>) -> u64 {
        match predicate {
            TermRef::NamedNode(predicate) => self
                .predicates
                .get(&predicate.into_owned())
                .copied()
                .unwrap_or(0),
            _ => 0,
        }
    }
}

#[cfg(all(test, feature = "allocation-profiling"))]
#[path = "scheduling_trace_tests.rs"]
mod trace_tests;
