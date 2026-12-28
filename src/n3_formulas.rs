//! N3 documents with formulas or variables, for RDFLib's Memory store (ADR 0094).
use pyo3::create_exception;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use serde::Serialize;
use turbo_rdf_io::{DocumentParser, N3Term, RdfSyntax};

use crate::Result;
use crate::errors::{Error, error};
use crate::rdf12::JsonTerm;

create_exception!(
    rdflib_turbo._native,
    FormulaDocumentError,
    PyValueError,
    "An N3 document with formulas or variables reached a native store, which has neither."
);

/// A term as `rdflib_turbo._formulas` reads it.
#[derive(Serialize)]
#[serde(untagged)]
enum Term<'a> {
    Rdf(JsonTerm<'a>),
    Formula { formula: u64 },
    Variable { variable: &'a str },
}

impl<'a> From<N3Term<'a>> for Term<'a> {
    fn from(term: N3Term<'a>) -> Self {
        match term {
            N3Term::Formula(formula) => Self::Formula { formula },
            N3Term::Variable(variable) => Self::Variable { variable },
            N3Term::Rdf(term) => Self::Rdf(JsonTerm::new(term)),
            other => unreachable!("an N3 term of a new kind: {other:?}"),
        }
    }
}

/// The statements as JSON rows, the number of formulas, and the prefixes.
type Document = (String, u64, Vec<(String, String)>);

/// Read a whole N3 document with its formulas and variables.
///
/// Returns the statements as JSON, `[formula, subject, predicate, object]`
/// each, the number of formulas, and the prefixes. Formulas are numbered from
/// one; zero is the document itself.
#[pyfunction]
#[pyo3(signature = (source, base=None))]
fn read_formulas(py: Python<'_>, source: &str, base: Option<&str>) -> PyResult<Document> {
    py.detach(|| read(source, base)).map_err(error)
}

fn read(source: &str, base: Option<&str>) -> Result<Document> {
    // bounded: the statements of one document that is in memory already.
    let mut rows = String::from("[");
    let (found, formulas) = DocumentParser::new(RdfSyntax::N3)
        .with_base_iri(base)
        .rename_blank_nodes()
        .parse_formulas(source, |statement| {
            if rows.len() > 1 {
                rows.push(',');
            }
            let row: (u64, Term<'_>, Term<'_>, Term<'_>) = (
                statement.formula,
                statement.subject.into(),
                statement.predicate.into(),
                statement.object.into(),
            );
            rows.push_str(
                &serde_json::to_string(&row).map_err(|cause| Error::Runtime(cause.to_string()))?,
            );
            Ok::<_, Error>(())
        })?;
    rows.push(']');
    Ok((rows, formulas, found.prefixes))
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add(
        "FormulaDocumentError",
        module.py().get_type::<FormulaDocumentError>(),
    )?;
    module.add_function(wrap_pyfunction!(read_formulas, module)?)
}
