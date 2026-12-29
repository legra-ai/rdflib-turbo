//! Literal checks: lexical validity by the standards, values as RDFLib has them.

mod cardinality;
mod comparison;
mod comparison_warning;
pub(crate) use comparison::Host as ComparisonHost;
mod context;
mod decimal;
mod duration_truthiness;
mod integer;
mod lexical;
mod lexical_space;
pub(super) mod list_truthiness;
mod numeric;
mod shortened;
mod signals;
mod text;
mod truthiness;
mod uri_reference;
pub(crate) use shacl_bindings::host_unicode as unicode;

pub(crate) use context::LexicalContext;
pub(crate) use lexical::LexicalFailure;
pub(super) use lexical::{LexicalResult, cardinality_zero, check};
pub(super) use numeric::{PythonNumericValue, parse_numeric};
pub(crate) use signals::SignalPublisher;
pub(super) use truthiness::truthy;

#[cfg(test)]
#[path = "diagnostic_datatypes/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "diagnostic_datatypes/signal_tests.rs"]
mod signal_tests;
