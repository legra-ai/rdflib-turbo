//! The numeric values of one substitution run; long numbers are converted once.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use oxigraph::model::{Literal, Term};

use crate::inference::diagnostic_datatypes::{LexicalContext, PythonNumericValue, parse_numeric};

/// The memory that one run may use for converted values.
const DEFAULT_LIMIT: usize = 32 * 1024 * 1024;

/// The estimated memory of one entry, apart from the texts of the literal and its key.
const ENTRY_OVERHEAD: usize = 192;

/// Converting a shorter text costs less than looking its result up.
const SHORTEST_KEPT: usize = 64;

/// What the substitution needs to know about a literal of a numeric datatype.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NumericClass {
    /// Literals with the same key have the same value.
    Comparable(Term),
    /// Never equal to anything.
    QuietNaN,
    /// Never equal to anything, and comparing it signals an invalid operation.
    SignalingNaN,
    /// The text has no value.
    Missing,
}

impl NumericClass {
    /// The key that this class shares with every literal of the same value.
    pub(super) fn into_key(self) -> Option<Term> {
        match self {
            Self::Comparable(key) => Some(key),
            Self::QuietNaN | Self::SignalingNaN | Self::Missing => None,
        }
    }

    fn key_len(&self) -> usize {
        match self {
            Self::Comparable(Term::Literal(key)) => key.value().len(),
            _ => 0,
        }
    }
}

impl From<PythonNumericValue> for NumericClass {
    fn from(value: PythonNumericValue) -> Self {
        match value {
            PythonNumericValue::Comparable(key) => {
                Self::Comparable(Literal::new_simple_literal(key.key()).into())
            }
            PythonNumericValue::QuietNaN => Self::QuietNaN,
            PythonNumericValue::SignalingNaN => Self::SignalingNaN,
            PythonNumericValue::Missing => Self::Missing,
        }
    }
}

#[derive(Debug, Default)]
struct Entries {
    // bounded: `ConvertedLiterals::limit` bytes, estimated from every entry's texts.
    classes: HashMap<Literal, NumericClass>,
    bytes: usize,
    #[cfg(test)]
    conversions: usize,
}

/// Converts literals to numbers, and keeps the results of long texts within a memory limit.
///
/// The time of a conversion grows faster than the length of the text, and the scan and
/// both sides of the rule's join ask for the same literals. SPARQL
/// functions receive terms and not their identifiers in the store, so the exact
/// literal is the key. Short texts, and those beyond the limit, are converted each time.
#[derive(Debug)]
pub(in crate::inference) struct ConvertedLiterals {
    context: LexicalContext,
    limit: usize,
    entries: Mutex<Entries>,
}

impl Default for ConvertedLiterals {
    fn default() -> Self {
        Self::new(LexicalContext::default())
    }
}

impl ConvertedLiterals {
    pub(super) fn new(context: LexicalContext) -> Self {
        Self::with_limit(context, DEFAULT_LIMIT)
    }

    pub(super) fn with_limit(context: LexicalContext, limit: usize) -> Self {
        Self {
            context,
            limit,
            entries: Mutex::default(),
        }
    }

    pub(super) fn context(&self) -> &LexicalContext {
        &self.context
    }

    /// The numeric class of a literal, or nothing when its datatype isn't numeric.
    pub(super) fn class(&self, literal: &Literal) -> Option<NumericClass> {
        let long = literal.value().len() >= SHORTEST_KEPT;
        if long && let Some(class) = self.entries().classes.get(literal) {
            return Some(class.clone());
        }
        // Not under the lock: a long number can take a while to convert.
        let class = NumericClass::from(parse_numeric(literal, &self.context)?);
        #[cfg(test)]
        {
            self.entries().conversions += 1;
        }
        if long {
            self.keep(literal, &class);
        }
        Some(class)
    }

    fn keep(&self, literal: &Literal, class: &NumericClass) {
        let size = ENTRY_OVERHEAD
            .saturating_add(literal.value().len())
            .saturating_add(literal.datatype().as_str().len())
            .saturating_add(class.key_len());
        let mut entries = self.entries();
        let bytes = entries.bytes.saturating_add(size);
        if bytes > self.limit {
            return;
        }
        if entries
            .classes
            .insert(literal.clone(), class.clone())
            .is_none()
        {
            entries.bytes = bytes;
        }
    }

    // Every change leaves the entries usable, so a panic elsewhere does no harm.
    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(super) fn conversions(&self) -> usize {
        self.entries().conversions
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.entries().bytes
    }
}
