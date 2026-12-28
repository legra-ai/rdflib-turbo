//! Typed native failures; construct Python exceptions after native locks drop.

use std::string::FromUtf8Error;

use pyo3::exceptions::{
    PyAttributeError, PyIndexError, PyNotImplementedError, PyRuntimeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyType};

use turbo_rdf_io::ParseError;

use crate::inference;
use crate::rdf12::NestingTooDeep;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Utf8(#[from] FromUtf8Error),
    #[error("Unsupported feature: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Runtime(String),
    #[error("{0}")]
    Attribute(String),
    #[error("Datatype conversion failed: {0:?}")]
    Lexical(inference::LexicalFailure),
    #[error(transparent)]
    Shacl(#[from] pyshacl_turbo_engine::Error),
    #[error(transparent)]
    CanonicalBudget(oxigraph::model::CanonicalizationBudgetExceeded),
    #[error("SPARQL evaluation failed: {0}")]
    Query(#[from] oxigraph::sparql::QueryEvaluationError),
    #[error(transparent)]
    Nesting(#[from] crate::rdf12::NestingTooDeep),
    /// An N3 document has formulas or variables, which no native store holds.
    #[error("{0}")]
    Formula(ParseError),
    /// An RDF 1.2 term reached an operation without a lossless representation.
    #[error("{0}")]
    Unrepresentable(String),
}

impl From<ParseError> for Error {
    fn from(error: ParseError) -> Self {
        match error {
            ParseError::TripleTermNesting { limit } => Self::Nesting(NestingTooDeep {
                depth: limit + 1,
                limit,
            }),
            ParseError::Utf8(invalid) => Self::Utf8(invalid),
            ParseError::Formula => Self::Formula(error),
            ParseError::BaseIri(_) | ParseError::Syntax(_) => Self::Invalid(error.to_string()),
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

pub(crate) fn error(error: Error) -> PyErr {
    match error {
        Error::Shacl(cause) => crate::shacl::error(cause),
        Error::Invalid(_) => PyValueError::new_err(error.to_string()),
        Error::Utf8(invalid) => utf8_error(&invalid),
        Error::Unsupported(_) => PyNotImplementedError::new_err(error.to_string()),
        Error::Attribute(message) => PyAttributeError::new_err(message),
        Error::Lexical(failure) => lexical_error(failure),
        Error::CanonicalBudget(exceeded) => crate::canonical::budget_error(exceeded),
        Error::Nesting(_) => crate::rdf12::TripleTermNestingError::new_err(error.to_string()),
        Error::Formula(_) => crate::n3_formulas::FormulaDocumentError::new_err(error.to_string()),
        Error::Unrepresentable(_) => {
            crate::rdf12::UnrepresentableTermError::new_err(error.to_string())
        }
        _ => PyRuntimeError::new_err(error.to_string()),
    }
}

/// Python's own `UnicodeDecodeError` for the same bytes.
fn utf8_error(invalid: &FromUtf8Error) -> PyErr {
    Python::attach(|py| {
        PyBytes::new(py, invalid.as_bytes())
            .call_method1("decode", ("utf-8",))
            .err()
            .unwrap_or_else(|| PyValueError::new_err(invalid.to_string()))
    })
}

fn lexical_error(failure: inference::LexicalFailure) -> PyErr {
    match failure {
        inference::LexicalFailure::IndexError => PyIndexError::new_err("string index out of range"),
        inference::LexicalFailure::DecimalInvalidOperation
        | inference::LexicalFailure::DecimalInvalidComparison => {
            Python::attach(|py| -> PyResult<PyErr> {
                let decimal = py.import("decimal")?;
                let exception = decimal.getattr("InvalidOperation")?.cast_into::<PyType>()?;
                let signal_name = match failure {
                    inference::LexicalFailure::DecimalInvalidOperation => "ConversionSyntax",
                    inference::LexicalFailure::DecimalInvalidComparison => "InvalidOperation",
                    inference::LexicalFailure::IndexError => unreachable!(),
                };
                let signal = decimal.getattr(signal_name)?;
                // bounded: one exact Decimal conversion signal in the reference exception's args.
                Ok(PyErr::from_type(exception, (vec![signal.unbind()],)))
            })
            .unwrap_or_else(|error| error)
        }
    }
}
