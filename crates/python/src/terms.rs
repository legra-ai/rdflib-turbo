//! Typed, interned RDF term batches for the RDFLib/native boundary.

use std::collections::HashMap;
use std::sync::Arc;

use pyo3::{IntoPyObjectExt, prelude::*};
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{Error, Result, serialize_graph};

pub(crate) type Record = (u8, String, Option<String>, Option<String>);
type QuadRecord = (usize, usize, usize, Option<usize>);
pub(crate) type Batch = (Vec<Record>, Vec<QuadRecord>);

pub(crate) enum Input {
    Terms(Batch),
    Boolean(
        Option<Arc<super::boolean_input::copy::InputCopy>>,
        Py<super::boolean_input::BooleanInput>,
    ),
    Text(String, super::InputFormat, Option<String>),
}

impl Input {
    pub fn read(source: &Bound<'_, PyAny>, format: &str, base: Option<&str>) -> PyResult<Self> {
        if format == "terms" {
            if source.is_instance_of::<super::boolean_input::BooleanInput>() {
                let owner: Py<super::boolean_input::BooleanInput> = source.extract()?;
                let data = owner.bind(source.py()).get().data.clone();
                return Ok(Self::Boolean(data, owner));
            }
            Ok(Self::Terms(source.extract()?))
        } else {
            Ok(Self::Text(
                source.extract()?,
                super::InputFormat::named(format)?,
                base.map(str::to_owned),
            ))
        }
    }

    pub fn with_readonly<T>(self, operation: impl FnOnce(Readonly<'_>) -> Result<T>) -> Result<T> {
        match self {
            Self::Boolean(Some(data), _) => operation(Readonly::Copy(&data)),
            Self::Boolean(None, _) => Err(Error::Invalid(
                "Borrowed DATA requires selected validation".into(),
            )),
            other => {
                let data = other.parse()?;
                operation(Readonly::Dataset(&data))
            }
        }
    }

    pub fn parse(self) -> Result<Dataset> {
        match self {
            Self::Terms(batch) => decode(batch),
            Self::Boolean(_, _) => Err(Error::Invalid(
                "Assessed input requires the observed validation mode".into(),
            )),
            Self::Text(source, format, base) => format.parse(&source, base.as_deref()),
        }
    }
}

/// Read-only input: a parsed dataset or a validation input's native copy.
pub(crate) enum Readonly<'a> {
    Dataset(&'a Dataset),
    Copy(&'a super::boolean_input::copy::InputCopy),
}

impl Readonly<'_> {
    pub fn contains(&self, quad: QuadRef<'_>) -> Result<bool> {
        match self {
            Self::Dataset(data) => Ok(data.contains(quad)),
            Self::Copy(data) => data.contains(quad),
        }
    }
}

pub(crate) enum Output {
    Terms(Batch),
    BooleanTerms(Batch, Vec<(usize, u8)>),
    Selected(super::selected_report::SelectedReport),
    Text(String),
}

impl Output {
    pub fn graph(data: &Dataset, direct: bool) -> Result<Self> {
        if direct {
            Ok(Self::Terms(encode(data)?))
        } else {
            Ok(Self::Text(serialize_graph(data)?))
        }
    }

    pub fn observed_report(
        data: &Dataset,
        direct: bool,
        values: &[(
            Term,
            pyshacl_turbo_engine::ReportTermRole,
            pyshacl_turbo_engine::BooleanObservation,
        )],
    ) -> Result<Self> {
        if values.is_empty() {
            return Self::graph(data, direct);
        }
        if !direct {
            return Err(Error::Invalid(
                "Observed report requires typed output".into(),
            ));
        }
        let (batch, occurrences) = encode_observed(data, values)?;
        if occurrences
            .iter()
            .any(|(_, v)| matches!(v, pyshacl_turbo_engine::BooleanObservation::Reported(_)))
        {
            Ok(Self::Selected(super::selected_report::SelectedReport::new(
                batch,
                occurrences,
            )?))
        } else {
            let states = occurrences
                .into_iter()
                .map(|(i, value)| match value {
                    pyshacl_turbo_engine::BooleanObservation::Attested(state) => {
                        Ok((i, state.code()))
                    }
                    _ => Err(Error::Invalid("Unpromoted selected report value".into())),
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Self::BooleanTerms(batch, states))
        }
    }

    pub fn expanded(
        data: &super::boolean_input::copy::InputCopy,
        additions: &Dataset,
    ) -> Result<Self> {
        let added = additions
            .iter()
            .filter_map(|quad| match data.contains(quad) {
                Ok(true) => None,
                Ok(false) => Some(Ok(quad.into_owned())),
                Err(error) => Some(Err(error)),
            });
        Ok(Self::Terms(encode_quads(
            data.quads().chain(added),
            Quad::as_ref,
        )?))
    }

    pub fn into_python(self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        match self {
            Self::Terms(batch) => batch.into_py_any(py),
            Self::BooleanTerms((records, quads), states) => {
                (records, quads, states).into_py_any(py)
            }
            Self::Text(text) => text.into_py_any(py),
            Self::Selected(report) => Py::new(py, report).map(|v| v.into_any()),
        }
    }
}

/// An owned term table and lazy validated quads, without graph indexes.
pub(crate) struct DecodedTerms {
    terms: Vec<Term>,
    quads: std::vec::IntoIter<QuadRecord>,
}

impl DecodedTerms {
    pub(crate) fn new((records, quads): Batch) -> Result<Self> {
        let terms = records
            .into_iter()
            .map(|(kind, value, datatype, language)| {
                Ok(match (kind, datatype, language) {
                    (0, None, None) => NamedNode::new(value)
                        .map_err(|e| Error::Invalid(e.to_string()))?
                        .into(),
                    (1, None, None) => BlankNode::new(value)
                        .map_err(|e| Error::Invalid(e.to_string()))?
                        .into(),
                    (2, None, Some(language)) => {
                        Literal::new_language_tagged_literal(value, language)
                            .map_err(|e| Error::Invalid(e.to_string()))?
                            .into()
                    }
                    (2, datatype, None) => match datatype {
                        Some(datatype) => Literal::new_typed_literal(
                            value,
                            NamedNode::new(datatype).map_err(|e| Error::Invalid(e.to_string()))?,
                        )
                        .into(),
                        None => Literal::new_simple_literal(value).into(),
                    },
                    _ => return Err(Error::Invalid("Invalid RDF term record".into())),
                })
            })
            .collect::<Result<Vec<Term>>>()?;
        Ok(Self {
            terms,
            quads: quads.into_iter(),
        })
    }

    fn term(&self, index: usize) -> Result<Term> {
        self.terms
            .get(index)
            .cloned()
            .ok_or_else(|| Error::Invalid("Invalid RDF term index".into()))
    }

    fn quad(&self, (s, p, o, g): QuadRecord) -> Result<Quad> {
        let subject = match self.term(s)? {
            Term::NamedNode(node) => NamedOrBlankNode::NamedNode(node),
            Term::BlankNode(node) => NamedOrBlankNode::BlankNode(node),
            _ => {
                return Err(Error::Invalid(
                    "RDF subjects must be IRIs or blank nodes".into(),
                ));
            }
        };
        let Term::NamedNode(predicate) = self.term(p)? else {
            return Err(Error::Invalid("RDF predicates must be IRIs".into()));
        };
        let graph = match g.map(|index| self.term(index)).transpose()? {
            None => GraphName::DefaultGraph,
            Some(Term::NamedNode(node)) => GraphName::NamedNode(node),
            Some(Term::BlankNode(node)) => GraphName::BlankNode(node),
            _ => {
                return Err(Error::Invalid(
                    "RDF graph names must be IRIs or blank nodes".into(),
                ));
            }
        };
        Ok(Quad::new(subject, predicate, self.term(o)?, graph))
    }
}

impl Iterator for DecodedTerms {
    type Item = Result<Quad>;

    fn next(&mut self) -> Option<Self::Item> {
        self.quads.next().map(|record| self.quad(record))
    }
}

/// The term one record describes.
pub(crate) fn term(record: Record) -> Result<Term> {
    DecodedTerms::new((vec![record], Vec::new()))?.term(0)
}

fn decode(batch: Batch) -> Result<Dataset> {
    let mut result = Dataset::new();
    for quad in DecodedTerms::new(batch)? {
        result.insert(quad?.as_ref());
    }
    Ok(result)
}

fn encode(data: &Dataset) -> Result<Batch> {
    encode_rows(data.iter())
}

/// The RDF 1.1 record a SHACL result term crosses to Python as.
///
/// SHACL result records have no RDF 1.2 encoding (ADR 0086): a triple term or
/// a directional literal fails explicitly rather than losing its structure.
pub(crate) fn record(term: Term) -> Result<Record> {
    Ok(match term {
        Term::NamedNode(node) => (0, node.into_string(), None, None),
        Term::BlankNode(node) => (1, node.into_string(), None, None),
        Term::Literal(literal) if literal.direction().is_some() => {
            return Err(Error::Unsupported(
                "SHACL results cannot carry RDF 1.2 directional literals".into(),
            ));
        }
        Term::Literal(literal) => (
            2,
            literal.value().to_owned(),
            (literal.language_tag().is_none() && literal.has_explicit_datatype())
                .then(|| literal.datatype().as_str().to_owned()),
            literal.language_tag().map(|tag| tag.text().to_owned()),
        ),
        Term::Triple(_) => {
            return Err(Error::Unsupported(
                "SHACL results cannot carry RDF 1.2 triple terms".into(),
            ));
        }
    })
}

fn encode_rows<'a>(rows: impl Iterator<Item = QuadRef<'a>>) -> Result<Batch> {
    encode_quads(rows.map(Ok), |quad| *quad)
}

/// Encode borrowed or owned rows, each read through `parts`.
fn encode_quads<T>(
    rows: impl Iterator<Item = Result<T>>,
    parts: impl for<'b> Fn(&'b T) -> QuadRef<'b>,
) -> Result<Batch> {
    let mut records = Vec::new();
    let mut indices = HashMap::new();
    let mut intern = |term: Term| -> Result<usize> {
        let term = SpelledTerm(term);
        if let Some(index) = indices.get(&term) {
            return Ok(*index);
        }
        let index = records.len();
        records.push(record(term.0.clone())?);
        indices.insert(term, index);
        Ok(index)
    };
    let quads = rows
        .map(|row| {
            let row = row?;
            let q = parts(&row);
            let subject = intern(q.subject.into_owned().into())?;
            let predicate = intern(q.predicate.into_owned().into())?;
            let object = intern(q.object.into_owned())?;
            let graph = match q.graph_name {
                GraphNameRef::DefaultGraph => None,
                GraphNameRef::NamedNode(node) => Some(intern(node.into_owned().into())?),
                GraphNameRef::BlankNode(node) => Some(intern(node.into_owned().into())?),
            };
            Ok((subject, predicate, object, graph))
        })
        .collect::<Result<_>>()?;
    Ok((records, quads))
}

fn encode_observed(
    data: &Dataset,
    values: &[(
        Term,
        pyshacl_turbo_engine::ReportTermRole,
        pyshacl_turbo_engine::BooleanObservation,
    )],
) -> Result<(
    Batch,
    Vec<(usize, pyshacl_turbo_engine::BooleanObservation)>,
)> {
    let lookup: HashMap<_, _> = values
        .iter()
        .map(|(s, role, state)| ((s.as_ref(), role.predicate()), state))
        .collect();
    if lookup.len() != values.len() {
        return Err(Error::Invalid("Duplicate Boolean report result".into()));
    }
    let mut occurrences = Vec::with_capacity(values.len());
    for (index, q) in data.iter().enumerate() {
        if let Some(state) = lookup.get(&(TermRef::from(q.subject), q.predicate.as_str())) {
            occurrences.push((index, (*state).clone()));
        }
    }
    if occurrences.len() != values.len() {
        return Err(Error::Invalid(
            "Missing Boolean report value occurrence".into(),
        ));
    }
    Ok((encode(data)?, occurrences))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_quads_validate_positions_lazily() {
        let records = vec![
            (0, "urn:s".into(), None, None),
            (0, "urn:p".into(), None, None),
            (2, "value".into(), None, None),
        ];
        let mut quads = DecodedTerms::new((
            records,
            vec![(0, 1, 2, None), (0, 1, 2, Some(2)), (99, 1, 2, None)],
        ))
        .unwrap();
        assert_eq!(
            quads.next().unwrap().unwrap().to_string(),
            "<urn:s> <urn:p> \"value\""
        );
        assert!(
            quads
                .next()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("graph names")
        );
        assert!(
            quads
                .next()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("term index")
        );
        assert!(quads.next().is_none());
    }

    #[test]
    fn rejects_malformed_records_and_indices() {
        assert!(decode((vec![(99, "invalid".into(), None, None)], vec![])).is_err());
        assert!(decode((vec![], vec![(0, 0, 0, None)])).is_err());
        let records = vec![
            (2, "literal".into(), None, None),
            (0, "urn:p".into(), None, None),
        ];
        assert!(decode((records.clone(), vec![(0, 1, 0, None)])).is_err());
        assert!(decode((records.clone(), vec![(1, 0, 0, None)])).is_err());
        assert!(decode((records, vec![(1, 1, 0, Some(0))])).is_err());
    }
}
