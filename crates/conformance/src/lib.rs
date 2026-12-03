//! Bounded profile selection. A declared target is never an activation proof.
#![forbid(unsafe_code)]

mod catalog;
mod parse;

pub use catalog::Specification;
pub use parse::ParseError;

use catalog::{Entry, Module};

/// Maximum configuration length in UTF-8 bytes, before trimming or parsing.
pub const MAX_PROFILE_BYTES: usize = 1024;

/// Reference implementations defining the closed initial compatibility cohort.
pub const REFERENCES: [(&str, &str); 3] = [
    ("rdflib", "7.6.0"),
    ("owlrl", "7.6.2"),
    ("pyshacl", "0.40.2"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Selection {
    Current,
    Compatibility,
    Standards([Option<&'static Entry>; 9]),
}

/// A checked requested profile, retaining the original diagnostic spelling.
/// Equality compares semantic selection, not input whitespace or field order.
#[derive(Debug, Clone)]
pub struct Request {
    original: String,
    selection: Selection,
}

impl PartialEq for Request {
    fn eq(&self, other: &Self) -> bool {
        self.selection == other.selection
    }
}
impl Eq for Request {}

impl Default for Request {
    fn default() -> Self {
        Self {
            original: "current".to_owned(),
            selection: Selection::Current,
        }
    }
}

impl Request {
    /// Preserve exactly the caller's input for diagnostics.
    pub fn original(&self) -> &str {
        &self.original
    }

    /// The selection family, distinct from its availability.
    pub fn kind(&self) -> &'static str {
        match self.selection {
            Selection::Current => "current",
            Selection::Compatibility => "compatibility",
            Selection::Standards(_) => "standards",
        }
    }

    /// Stable canonical field order; this alone is not an execution cache key.
    /// An owner must also bind its provider/build and semantic policy identity.
    pub fn canonical(&self) -> String {
        match &self.selection {
            Selection::Current => "current".to_owned(),
            Selection::Compatibility => {
                let mut value = "compat=".to_owned();
                for (index, (name, version)) in REFERENCES.iter().enumerate() {
                    if index != 0 {
                        value.push(',');
                    }
                    value.push_str(name);
                    value.push('@');
                    value.push_str(version);
                }
                value
            }
            Selection::Standards(_) => {
                let mut value = String::new();
                for spec in self.specifications() {
                    if !value.is_empty() {
                        value.push(';');
                    }
                    value.push_str(spec.module);
                    value.push('=');
                    value.push_str(spec.level);
                }
                value
            }
        }
    }

    /// Iterate selected normative documents only; missing modules stay disabled.
    pub fn specifications(&self) -> impl Iterator<Item = Specification> + '_ {
        Module::ALL.into_iter().filter_map(|module| {
            let Selection::Standards(entries) = &self.selection else {
                return None;
            };
            entries[module.index()].map(|entry| entry.specification())
        })
    }

    /// Explain why a recognized target is not activated by this runtime slice.
    /// `current` preserves existing behaviour and carries no standards claim.
    pub fn unavailable_reason(&self) -> Option<&'static str> {
        match self.selection {
            Selection::Current => None,
            Selection::Compatibility => Some(
                "Exact reference compatibility is not activated: current behaviour retains documented intentional differences",
            ),
            Selection::Standards(_) => Some(
                "Complete standards profiles are not activated: the requested levels require their conformance and integration gates",
            ),
        }
    }

    /// Refuse an unavailable request. Never substitute `current` or a weaker level.
    pub fn require_available(&self) -> Result<(), UnavailableProfile> {
        match self.unavailable_reason() {
            None => Ok(()),
            Some(reason) => Err(UnavailableProfile {
                canonical: self.canonical(),
                reason,
            }),
        }
    }
}

/// A recognized but unavailable complete profile.
#[derive(Debug, thiserror::Error)]
#[error("{reason}; requested {canonical}; supported alternative: current")]
pub struct UnavailableProfile {
    canonical: String,
    reason: &'static str,
}
