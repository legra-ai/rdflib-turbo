//! `sh:class` membership resolved once per class per call.
//!
//! A class's subclasses are resolved on its first use. Values are then probed
//! for a type among them, each (value, class) pair once while the memo holds
//! it. A class probed often enough has its instances read, as one stream over
//! `rdf:type` of the class and its subclasses, when they fit the call's
//! budget; membership is then a set lookup. Each read is limited to a multiple
//! of the probes already made, so reading never costs more than probing did.

use std::collections::{HashMap, HashSet};

use super::traversal_cache::BoundedCache;
use super::*;

/// Most subclasses a closure may hold before membership walks each value's types.
const CLASS_CLOSURE_LIMIT: usize = 4096;
/// Most classes whose resolution a call retains.
const CLASS_LIMIT: usize = 256;
/// Most instance terms all of a call's resolved classes may retain together.
const INSTANCE_BUDGET: usize = 131_072;
/// Probes of one class before its instances are first read.
const FIRST_READ: usize = 64;
/// Instances one read may stream, per probe already made.
const READ_PER_PROBE: usize = 8;

/// How one class's membership is decided during a call.
enum ClassMembership {
    // bounded: the call's INSTANCE_BUDGET covers every retained instance set.
    /// Every instance of the class.
    Instances(HashSet<Term>),
    /// The class and its subclasses: a value is probed for a type among them.
    Classes {
        // bounded: at most CLASS_CLOSURE_LIMIT classes.
        classes: HashSet<Term>,
        probes: usize,
        next_read: usize,
    },
    /// Too many subclasses to retain: walk each value's types upwards.
    Unbounded,
}

impl ClassMembership {
    fn resolve(data: &(impl GraphRead + ?Sized), class: &Term) -> Result<Self> {
        let mut classes = HashSet::new();
        let mut pending = vec![class.clone()];
        while let Some(current) = pending.pop() {
            if !classes.insert(current.clone()) {
                continue;
            }
            if classes.len() > CLASS_CLOSURE_LIMIT {
                return Ok(Self::Unbounded);
            }
            pending.extend(subjects(data, &iri(RDFS, "subClassOf"), Some(&current))?);
        }
        Ok(Self::Classes {
            classes,
            probes: 0,
            next_read: FIRST_READ,
        })
    }

    /// Probe one value's types.
    fn probe(
        &mut self,
        data: &(impl GraphRead + ?Sized),
        value: &Term,
        class: &Term,
    ) -> Result<bool> {
        #[cfg(test)]
        super::evaluation::MEMBERSHIP_PROBES.with(|count| count.set(count.get() + 1));
        match self {
            Self::Instances(instances) => Ok(instances.contains(value)),
            Self::Classes {
                classes, probes, ..
            } => {
                *probes += 1;
                Ok(objects(data, value, &iri(RDF, "type"))?
                    .iter()
                    .any(|kind| classes.contains(kind)))
            }
            Self::Unbounded => super::evaluation::is_instance(data, value, class),
        }
    }

    /// The instance-read limit due now, if a read is due.
    fn read_due(&self, budget: usize) -> Option<usize> {
        match self {
            Self::Classes {
                probes, next_read, ..
            } if probes >= next_read => Some(budget.min(probes * READ_PER_PROBE)),
            Self::Classes { .. } | Self::Instances(_) | Self::Unbounded => None,
        }
    }

    /// Read every instance, up to `limit`; past it, probe on and read again later.
    fn read_instances(&mut self, data: &(impl GraphRead + ?Sized), limit: usize) -> Result<usize> {
        let Self::Classes {
            classes, next_read, ..
        } = self
        else {
            return Ok(0);
        };
        let mut instances = HashSet::new();
        for class in classes.iter() {
            for row in data.matching_quads(
                None,
                Some(iri(RDF, "type").as_ref().into()),
                Some(class.as_ref()),
                Some(GraphNameRef::DefaultGraph),
            ) {
                instances.insert(row?.subject);
                if instances.len() > limit {
                    *next_read *= 2;
                    return Ok(0);
                }
            }
        }
        let read = instances.len();
        *self = Self::Instances(instances);
        Ok(read)
    }

    /// Decide one value, reading the class's instances once probing has paid for it.
    fn decide(
        &mut self,
        data: &(impl GraphRead + ?Sized),
        value: &Term,
        class: &Term,
        memo: &mut BoundedCache<(Term, Term), bool>,
        budget: &mut usize,
    ) -> Result<bool> {
        if let Self::Instances(instances) = self {
            return Ok(instances.contains(value));
        }
        let key = (value.clone(), class.clone());
        if let Some(result) = memo.get(&key) {
            return Ok(*result);
        }
        let result = self.probe(data, value, class)?;
        if let Some(limit) = self.read_due(*budget) {
            *budget -= self.read_instances(data, limit)?;
        }
        memo.insert(key, result, 1);
        Ok(result)
    }
}

/// The classes resolved during one call, within the call's instance budget.
pub(super) struct ClassMemberships {
    // bounded: at most CLASS_LIMIT classes and INSTANCE_BUDGET instance terms.
    classes: HashMap<Term, ClassMembership>,
    instance_budget: usize,
    initial_budget: usize,
}

impl ClassMemberships {
    pub(super) fn new() -> Self {
        Self::with_budget(INSTANCE_BUDGET)
    }

    pub(super) fn with_budget(instance_budget: usize) -> Self {
        Self {
            classes: HashMap::new(),
            instance_budget,
            initial_budget: instance_budget,
        }
    }

    pub(super) fn clear(&mut self) {
        self.classes.clear();
        self.instance_budget = self.initial_budget;
    }

    /// Whether `value` is a SHACL instance of `class`.
    ///
    /// Past `CLASS_LIMIT` classes a further class is not resolved: its values
    /// walk their types upwards, as an unresolved class always did.
    pub(super) fn has_instance(
        &mut self,
        data: &(impl GraphRead + ?Sized),
        value: &Term,
        class: &Term,
        memo: &mut BoundedCache<(Term, Term), bool>,
    ) -> Result<bool> {
        if let Some(membership) = self.classes.get_mut(class) {
            return membership.decide(data, value, class, memo, &mut self.instance_budget);
        }
        if self.classes.len() >= CLASS_LIMIT {
            return ClassMembership::Unbounded.decide(data, value, class, memo, &mut 0);
        }
        let membership = ClassMembership::resolve(data, class)?;
        self.classes
            .entry(class.clone())
            .or_insert(membership)
            .decide(data, value, class, memo, &mut self.instance_budget)
    }
}
