//! Which part of a shapes graph an error is about.
use crate::{Error, Result};

/// The kind of declaration that could not be loaded.
///
/// A host maps each kind to the exception class that its users expect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeclarationKind {
    /// A shape, its targets, a path without a known form, or a list of shapes.
    Shape,
    /// A constraint, a constraint component, a type of target or a function.
    Constraint,
    /// The body of a rule.
    Rule,
    /// A value of `sh:rule` that is not of a known type of rule.
    RuleType,
    /// A declaration for which no more specific kind exists, such as a path
    /// with too few members.
    General,
}

/// Says which kind of declaration was being read when an error occurred.
pub(crate) trait DeclaredIn {
    /// Give an error that has no kind yet this kind. An inner call wins.
    fn declared_in(self, kind: DeclarationKind) -> Self;
}

impl<T> DeclaredIn for Result<T> {
    fn declared_in(self, kind: DeclarationKind) -> Self {
        self.map_err(|error| match error {
            Error::Invalid(message) => Error::Malformed { kind, message },
            error => error,
        })
    }
}
