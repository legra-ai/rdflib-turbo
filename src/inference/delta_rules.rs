//! Semi-naive evaluation of flat rules against the previous round's additions.
//!
//! A derivation whose premises were all visible in an earlier round was already
//! concluded there. Each rule is therefore evaluated once per body atom, with
//! that atom restricted to the statements the previous round added.
use std::collections::HashMap;

use datalog_structural_model::{Atom, BuiltinFilter, Literal, Rule, Term as RuleTerm};
use oxigraph::model::*;
use rdf_reasoning::TRIPLE_RELATION;

use super::backend::Graph;
use super::pending::{Added, Additions, Pending};
use crate::{Error, Result};

/// Distinct variables one flat catalogue rule may bind.
const MAX_VARIABLES: usize = 10;

/// Values bound so far, borrowed from the additions and the rows being joined.
type Bindings<'t> = [Option<TermRef<'t>>; MAX_VARIABLES];

enum Slot {
    Constant(Term),
    Variable(usize),
}

impl Slot {
    fn value<'t>(&'t self, bindings: &Bindings<'t>) -> Option<TermRef<'t>> {
        match self {
            Self::Constant(term) => Some(term.as_ref()),
            Self::Variable(index) => bindings[*index],
        }
    }
}

struct Pattern([Slot; 3]);

impl Pattern {
    fn variables(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().filter_map(|slot| match slot {
            Slot::Variable(index) => Some(*index),
            Slot::Constant(_) => None,
        })
    }

    fn values<'t>(&'t self, bindings: &Bindings<'t>) -> [Option<TermRef<'t>>; 3] {
        [
            self.0[0].value(bindings),
            self.0[1].value(bindings),
            self.0[2].value(bindings),
        ]
    }

    /// Extend the bindings with one statement, or report that it does not match.
    fn bind<'t>(&'t self, statement: [TermRef<'t>; 3], bindings: &mut Bindings<'t>) -> bool {
        for (slot, term) in self.0.iter().zip(statement) {
            match slot.value(bindings) {
                Some(value) if value != term => return false,
                Some(_) => {}
                None => {
                    if let Slot::Variable(index) = slot {
                        bindings[*index] = Some(term);
                    }
                }
            }
        }
        true
    }
}

/// The join order used when one body atom reads the previous round's additions.
struct Plan {
    seed: usize,
    /// Atoms joined once for all added statements sharing the seed's join values.
    shared: Vec<usize>,
    /// Atoms that also need values particular to one added statement.
    particular: Vec<usize>,
    /// Seed positions whose values the shared atoms read, besides the predicate.
    by_subject: bool,
    by_object: bool,
}

/// One rule body with every head concluded from it.
pub(super) struct DeltaRule {
    heads: Vec<Pattern>,
    body: Vec<Pattern>,
    different: Vec<(Slot, Slot)>,
    plans: Vec<Plan>,
}

#[derive(Default)]
struct Variables<'r>(Vec<&'r str>);

impl<'r> Variables<'r> {
    fn slot(&mut self, term: &'r RuleTerm) -> Result<Slot> {
        match term {
            RuleTerm::Constant(value) => NamedNode::new(value.as_str())
                .map(|node| Slot::Constant(node.into()))
                .map_err(|error| Error::Unsupported(format!("Invalid rule IRI: {error}"))),
            RuleTerm::Variable(variable) => {
                let name = variable.as_str();
                if let Some(index) = self.0.iter().position(|known| *known == name) {
                    return Ok(Slot::Variable(index));
                }
                if self.0.len() == MAX_VARIABLES {
                    return Err(Error::Unsupported(
                        "Shared inference rule binds too many variables".into(),
                    ));
                }
                self.0.push(name);
                Ok(Slot::Variable(self.0.len() - 1))
            }
            _ => Err(Error::Unsupported(
                "Shared inference adapter requires flat terms".into(),
            )),
        }
    }

    fn pattern(&mut self, atom: &'r Atom) -> Result<Pattern> {
        let [subject, predicate, object] = atom.terms.as_slice() else {
            return Err(Error::Unsupported(
                "Shared inference adapter requires the three-place RDF triple relation".into(),
            ));
        };
        Ok(Pattern([
            self.slot(subject)?,
            self.slot(predicate)?,
            self.slot(object)?,
        ]))
    }
}

impl DeltaRule {
    /// Whether every body atom reads stored statements rather than a virtual relation.
    pub(super) fn supports(rule: &Rule) -> bool {
        rule.body.iter().all(|literal| match literal {
            Literal::Positive(atom) => atom.predicate.as_str() == TRIPLE_RELATION,
            Literal::Filter(BuiltinFilter::Ne(..)) => true,
            _ => false,
        })
    }

    /// Lower the common body of `rules`, which must agree on it exactly.
    pub(super) fn try_new(heads: &[&Atom], body: &[Literal]) -> Result<Self> {
        let mut variables = Variables::default();
        let mut patterns = Vec::new();
        let mut different = Vec::new();
        for literal in body {
            match literal {
                Literal::Positive(atom) => patterns.push(variables.pattern(atom)?),
                Literal::Filter(BuiltinFilter::Ne(left, right)) => {
                    different.push((variables.slot(left)?, variables.slot(right)?));
                }
                _ => {
                    return Err(Error::Unsupported(
                        "Shared inference adapter requires positive triples or exact inequality"
                            .into(),
                    ));
                }
            }
        }
        let heads = heads
            .iter()
            .map(|head| variables.pattern(head))
            .collect::<Result<Vec<_>>>()?;
        let plans = (0..patterns.len())
            .map(|seed| Plan::new(seed, &patterns))
            .collect();
        Ok(Self {
            heads,
            body: patterns,
            different,
            plans,
        })
    }

    /// Conclude every head that uses at least one of the previous round's additions.
    pub(super) fn apply(
        &self,
        data: &impl Graph,
        additions: &AddedStatements<'_>,
        pending: &mut Pending,
    ) -> Result<()> {
        for plan in &self.plans {
            let pattern = &self.body[plan.seed];
            match &pattern.0[1] {
                Slot::Constant(predicate) => {
                    if let Some(added) = additions.0.get(&predicate.as_ref()) {
                        self.join_predicate(data, plan, predicate.as_ref(), added, pending)?;
                    }
                }
                Slot::Variable(_) => {
                    for (predicate, added) in &additions.0 {
                        self.join_predicate(data, plan, *predicate, added, pending)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn join_predicate(
        &self,
        data: &impl Graph,
        plan: &Plan,
        predicate: TermRef<'_>,
        added: &[Added<'_>],
        pending: &mut Pending,
    ) -> Result<()> {
        // Constants and inequalities within the seed discard statements before
        // any join: most added statements match no given rule.
        let seed = &self.body[plan.seed];
        let matching = added.iter().filter(|added| {
            let quad = added.quad();
            let mut bindings = [None; MAX_VARIABLES];
            seed.bind([quad.subject, predicate, quad.object], &mut bindings)
                && self.distinct(&bindings)
        });
        // bounded: references to the additions of one predicate, for one plan.
        let mut groups: HashMap<[Option<TermRef<'_>>; 2], Vec<Added<'_>>> = HashMap::new();
        for added in matching {
            let quad = added.quad();
            groups
                .entry([
                    plan.by_subject.then_some(quad.subject),
                    plan.by_object.then_some(quad.object),
                ])
                .or_default()
                .push(*added);
        }
        for ([subject, object], added) in &groups {
            self.join_group(
                data,
                plan,
                [*subject, Some(predicate), *object],
                added,
                pending,
            )?;
        }
        Ok(())
    }

    /// Join statements that agree on every value the shared atoms read.
    fn join_group(
        &self,
        data: &impl Graph,
        plan: &Plan,
        common: [Option<TermRef<'_>>; 3],
        added: &[Added<'_>],
        pending: &mut Pending,
    ) -> Result<()> {
        let seed = &self.body[plan.seed];
        let mut bindings = [None; MAX_VARIABLES];
        for (slot, value) in seed.0.iter().zip(common) {
            if let (Slot::Variable(index), Some(value)) = (slot, value) {
                bindings[*index] = Some(value);
            }
        }
        let [_, Some(predicate), _] = common else {
            unreachable!("additions are grouped by predicate");
        };
        self.join(data, &plan.shared, &bindings, &mut |bindings| {
            for added in added {
                let quad = added.quad();
                let mut bindings = *bindings;
                if !seed.bind([quad.subject, predicate, quad.object], &mut bindings)
                    || !self.distinct(&bindings)
                {
                    continue;
                }
                self.join(data, &plan.particular, &bindings, &mut |bindings| {
                    self.conclude(data, bindings, pending)
                })?;
            }
            Ok(())
        })
    }

    fn join(
        &self,
        data: &impl Graph,
        atoms: &[usize],
        bindings: &Bindings<'_>,
        found: &mut dyn FnMut(&Bindings<'_>) -> Result<()>,
    ) -> Result<()> {
        let Some((&atom, remaining)) = atoms.split_first() else {
            return found(bindings);
        };
        let pattern = &self.body[atom];
        let [subject, predicate, object] = pattern.values(bindings);
        if let (Some(subject), Some(predicate), Some(object)) = (subject, predicate, object) {
            // A fully bound premise needs no decoded row.
            let premise = GeneralizedQuadRef {
                subject,
                predicate,
                object,
                graph_name: GraphNameRef::DefaultGraph,
            };
            return if data.reads(premise)? {
                self.join(data, remaining, bindings, found)
            } else {
                Ok(())
            };
        }
        for quad in data.quads(subject, predicate, object) {
            let quad = quad?;
            let mut bindings = *bindings;
            let statement = [
                quad.subject.as_ref(),
                quad.predicate.as_ref(),
                quad.object.as_ref(),
            ];
            if pattern.bind(statement, &mut bindings) && self.distinct(&bindings) {
                self.join(data, remaining, &bindings, found)?;
            }
        }
        Ok(())
    }

    /// Whether the values bound so far satisfy every exact inequality.
    fn distinct(&self, bindings: &Bindings<'_>) -> bool {
        self.different.iter().all(|(left, right)| {
            match (left.value(bindings), right.value(bindings)) {
                (Some(left), Some(right)) => left != right,
                _ => true,
            }
        })
    }

    fn conclude(
        &self,
        data: &impl Graph,
        bindings: &Bindings<'_>,
        pending: &mut Pending,
    ) -> Result<()> {
        for head in &self.heads {
            let [Some(subject), Some(predicate), Some(object)] = head.values(bindings) else {
                return Err(Error::Unsupported("Unsafe shared inference rule".into()));
            };
            pending.push_ref(
                data,
                GeneralizedQuadRef {
                    subject,
                    predicate,
                    object,
                    graph_name: GraphNameRef::DefaultGraph,
                },
            )?;
        }
        Ok(())
    }
}

impl Plan {
    fn new(seed: usize, body: &[Pattern]) -> Self {
        let predicate: Vec<_> = Pattern::variable(&body[seed].0[1]).into_iter().collect();
        let seeded: Vec<_> = body[seed].variables().collect();
        let mut bound = seeded.clone();
        let mut remaining: Vec<_> = (0..body.len()).filter(|&atom| atom != seed).collect();
        let mut order = Vec::new();
        while !remaining.is_empty() {
            let mut best = 0;
            let mut best_rank = None;
            for (index, &atom) in remaining.iter().enumerate() {
                let unbound = body[atom]
                    .variables()
                    .filter(|variable| !bound.contains(variable))
                    .count();
                // Schema atoms read only the shared predicate, so one lookup
                // serves every added statement; a variable predicate scans most.
                let particular = body[atom]
                    .variables()
                    .any(|variable| seeded.contains(&variable) && !predicate.contains(&variable));
                let disconnected = !body[atom]
                    .variables()
                    .any(|variable| bound.contains(&variable));
                let wildcard = Pattern::variable(&body[atom].0[1])
                    .is_some_and(|variable| !bound.contains(&variable));
                let distant = !body[atom]
                    .variables()
                    .any(|variable| seeded.contains(&variable));
                let rank = (disconnected, wildcard, unbound, distant, particular);
                if best_rank.is_none_or(|known| rank < known) {
                    best = index;
                    best_rank = Some(rank);
                }
            }
            let atom = remaining.remove(best);
            bound.extend(body[atom].variables());
            order.push(atom);
        }
        // The first atom decides which seed values its lookup shares.
        let shared_values: Vec<_> = order.first().map_or_else(Vec::new, |&atom| {
            body[atom]
                .variables()
                .filter(|variable| seeded.contains(variable))
                .collect()
        });
        let is_shared = |variable: usize| {
            !seeded.contains(&variable)
                || predicate.contains(&variable)
                || shared_values.contains(&variable)
        };
        let split = order
            .iter()
            .position(|&atom| !body[atom].variables().all(is_shared))
            .unwrap_or(order.len());
        let particular = order.split_off(split);
        let reads = |slot: &Slot| {
            Pattern::variable(slot).is_some_and(|variable| shared_values.contains(&variable))
        };
        Self {
            seed,
            shared: order,
            particular,
            by_subject: reads(&body[seed].0[0]),
            by_object: reads(&body[seed].0[2]),
        }
    }
}

impl Pattern {
    fn variable(slot: &Slot) -> Option<usize> {
        match slot {
            Slot::Variable(index) => Some(*index),
            Slot::Constant(_) => None,
        }
    }
}

/// The previous round's additions, indexed by predicate.
pub(super) struct AddedStatements<'a>(HashMap<TermRef<'a>, Vec<Added<'a>>>);

impl<'a> AddedStatements<'a> {
    /// Index only statements this graph reads; a destination can be write-only.
    pub(super) fn new(data: &impl Graph, additions: &'a Additions) -> Result<Self> {
        // bounded: references into the retained additions of one round.
        let mut index: HashMap<_, Vec<_>> = HashMap::new();
        for added in additions.iter() {
            let quad = added.quad();
            if data.reads(quad)? {
                index.entry(quad.predicate).or_default().push(added);
            }
        }
        Ok(Self(index))
    }

    /// Every added statement with this predicate.
    pub(super) fn with_predicate<'s>(
        &'s self,
        predicate: TermRef<'s>,
    ) -> impl Iterator<Item = GeneralizedQuadRef<'s>> {
        self.0
            .get(&predicate)
            .into_iter()
            .flatten()
            .map(|added| added.quad())
    }
}

#[cfg(test)]
#[path = "delta_rules_tests.rs"]
mod tests;
