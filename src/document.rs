//! RDF documents accepted at the Python boundary: text, or bytes as stored.
use oxigraph::model::{GeneralizedQuadRef, QuadRef};
use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;
use pyo3::types::PyBytes;
use turbo_rdf_io::{CharacterEncoding, Declarations, DocumentParser, ParseError, XmlStart};

use crate::errors::error;

/// One document, owned so that another thread can read it.
#[derive(Debug)]
pub(crate) enum Document {
    /// Text that is already decoded, whatever encoding it names.
    Text(String),
    /// Bytes as they were stored or sent, with the encoding that the caller
    /// knows, if any.
    Bytes(PyBackedBytes, Option<CharacterEncoding>),
}

impl Document {
    /// The document in `source`, a `str` or `bytes`. `encoding` is what the
    /// caller says about the bytes of an RDF/XML document.
    pub(crate) fn extract(source: &Bound<'_, PyAny>, encoding: Option<&str>) -> PyResult<Self> {
        let Ok(bytes) = source.cast::<PyBytes>() else {
            return Ok(Self::Text(source.extract()?));
        };
        let document = bytes.as_bytes();
        // The codec refuses an unknown name even after a byte order mark.
        let unmarked = document.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(document);
        if let Some(name) = encoding.or_else(|| XmlStart::new(unmarked).declared_encoding())
            && name.parse::<CharacterEncoding>().is_err()
            && Self::is_utf_8_in_python(source.py(), name)
        {
            let text = ParseError::check_utf_8(document).map_err(|cause| error(cause.into()))?;
            return Ok(Self::Text(text.into()));
        }
        let Some(name) = encoding.or_else(|| XmlStart::new(document).declared_encoding()) else {
            return Ok(Self::Bytes(bytes.clone().into(), None));
        };
        let known = name.parse::<CharacterEncoding>();
        if !known
            .as_ref()
            .is_ok_and(|known| Self::same_in_python(*known))
            && let Some(page) = CodePage::of_python(source.py(), name)
        {
            return page.decode(name, document).map(Self::Text);
        }
        let known = match encoding {
            Some(_) => Some(known.map_err(CodePage::error)?),
            // The codec reads the name itself, and refuses it with its place.
            None => None,
        };
        Ok(Self::Bytes(bytes.clone().into(), known))
    }

    /// Whether `name` is one of Python's names for UTF-8, such as `utf_8` or `U8`.
    fn is_utf_8_in_python(py: Python<'_>, name: &str) -> bool {
        py.import("codecs")
            .and_then(|codecs| codecs.call_method1("lookup", (name,)))
            .and_then(|codec| codec.getattr("name"))
            .and_then(|name| name.extract::<String>())
            .is_ok_and(|name| matches!(name.as_str(), "utf-8" | "utf-8-sig"))
    }

    /// Whether the codec reads the same characters in `encoding` as Python.
    fn same_in_python(encoding: CharacterEncoding) -> bool {
        let name = encoding.name();
        matches!(name, "UTF-8" | "US-ASCII" | "ISO-8859-1") || name.starts_with("UTF-16")
    }

    /// Hand each statement to `sink`, as [`DocumentParser::parse`] does.
    pub(crate) fn parse<E: From<ParseError>>(
        &self,
        parser: DocumentParser<'_>,
        sink: impl FnMut(QuadRef<'_>) -> Result<(), E>,
    ) -> Result<Declarations, E> {
        match self {
            Self::Text(text) => parser.parse(text, sink),
            Self::Bytes(bytes, encoding) => {
                parser.with_encoding(*encoding).parse_bytes(bytes, sink)
            }
        }
    }

    /// As [`Self::parse`], for [`DocumentParser::parse_generalized`].
    pub(crate) fn parse_generalized<E: From<ParseError>>(
        &self,
        parser: DocumentParser<'_>,
        sink: impl FnMut(GeneralizedQuadRef<'_>) -> Result<(), E>,
    ) -> Result<Declarations, E> {
        let text = match self {
            Self::Text(text) => text,
            Self::Bytes(bytes, _) => ParseError::check_utf_8(bytes)?,
        };
        parser.parse_generalized(text, sink)
    }
}

#[cfg(test)]
impl From<&str> for Document {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

/// An encoding of Python with one byte for each character. RDFLib's XML parser
/// reads these by the same table. The codec lacks some, such as `cp437`, and
/// reads others as web browsers do: bytes that Windows-1252 leaves undefined are
/// control characters there, and KOI8-U has two other letters.
struct CodePage(Vec<char>);

impl CodePage {
    /// The table of Python's codec `name`; `None` if there is none or if XML
    /// markup is not ASCII in it.
    fn of_python(py: Python<'_>, name: &str) -> Option<Self> {
        // bounded: a table of 256 characters.
        let every: [u8; 256] = std::array::from_fn(|byte| byte.to_le_bytes()[0]);
        let table: String = PyBytes::new(py, &every)
            .call_method1("decode", (name, "replace"))
            .and_then(|text| text.extract())
            .ok()?;
        let table: Vec<char> = table.chars().collect();
        let ascii = every.iter().take_while(|byte| byte.is_ascii());
        (table.len() == every.len() && ascii.zip(&table).all(|(a, b)| char::from(*a) == *b))
            .then_some(Self(table))
    }

    fn decode(&self, name: &str, document: &[u8]) -> PyResult<String> {
        let mut text = String::with_capacity(document.len());
        for (place, byte) in document.iter().enumerate() {
            match self.0[usize::from(*byte)] {
                char::REPLACEMENT_CHARACTER => {
                    return Err(Self::error(format!("invalid {name} at byte {place}")));
                }
                character => text.push(character),
            }
        }
        Ok(text)
    }

    fn error(reason: impl std::fmt::Display) -> PyErr {
        pyo3::exceptions::PyValueError::new_err(format!("Parser error: {reason}"))
    }
}
