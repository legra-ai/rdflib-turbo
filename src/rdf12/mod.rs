//! RDF 1.2 terms at the native boundary: nesting bounds, typed transport, errors (ADR 0086).
mod direction;
mod exception;
mod json_term;
mod lexical;
mod nesting;
#[cfg(test)]
mod tests;

pub(crate) use direction::Direction;
pub(crate) use exception::{TripleTermNestingError, UnrepresentableTermError, register};
pub(crate) use json_term::JsonTerm;
pub(crate) use lexical::LexicalTermExt;
pub(crate) use nesting::{Nesting, NestingTooDeep};
