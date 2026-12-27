//! RDF/XML.

use std::borrow::Cow;
use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::QuadRef;
use rdf_structural_model::{BlankNodeOrigin, GraphName};
use rdf_xml_codec::{CharacterEncoding, Config, Error, RdfXmlReader, ReaderBuffers, Writer};

use super::ready::ready;
use super::statements::Statements;
use super::views::xml as views;
use super::{LENGTH_LIMIT, SCOPE, TRIPLE_TERM_LIMIT};
use crate::parser::Prefixes;
use crate::{DocumentParser, ParseError, WriteError};

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, its memory budget and what it keeps of its
/// working state.
static BUFFERS: Mutex<Option<ReaderBuffers>> = Mutex::new(None);

fn scope() -> Iri<String> {
    Iri::parse_owned(SCOPE.to_owned()).expect("the constant scope is an IRI")
}

/// One RDF/XML document in memory.
pub(crate) struct XmlDocument<'a> {
    reader: RdfXmlReader<&'a [u8]>,
}

impl<'a> XmlDocument<'a> {
    pub(crate) fn new(parser: &DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        Self::check_declared_encoding(text)?;
        let config = match parser.base_iri()? {
            Some(base) => Config::new(scope(), base, LENGTH_LIMIT),
            None => Config::without_base(scope(), LENGTH_LIMIT),
        }
        .with_state_limits(LENGTH_LIMIT, LENGTH_LIMIT)
        .with_max_depth(LENGTH_LIMIT)
        .with_declared_prefixes(LENGTH_LIMIT)
        .with_encoding(CharacterEncoding::UTF_8);
        let buffers = BUFFERS.lock().ok().and_then(|mut kept| kept.take());
        Ok(Self {
            reader: RdfXmlReader::with_buffers(
                text.as_bytes(),
                config,
                buffers.unwrap_or_default(),
            ),
        })
    }

    /// Refuses a document that says it has another encoding. The text is UTF-8
    /// here, so the codec must not decode it again. Whether the declaration is
    /// valid is for the codec to tell.
    fn check_declared_encoding(text: &str) -> Result<(), ParseError> {
        let document = text.strip_prefix('\u{feff}').unwrap_or(text);
        let declared = document
            .strip_prefix("<?xml")
            .filter(|rest| rest.starts_with([' ', '\t', '\r', '\n']))
            .and_then(|rest| rest.split_once("?>"))
            .and_then(|(attributes, _)| Self::encoding_in(attributes));
        if declared.is_none_or(|name| name.eq_ignore_ascii_case("UTF-8")) {
            return Ok(());
        }
        let position = text.len() - document.len();
        let reason = Error::Unsupported("only UTF-8 XML 1.0");
        Err(ParseError::Syntax(format!(
            "Parser error at line 1, byte {position}: {reason}"
        )))
    }

    /// The value of `encoding` among the attributes of an XML declaration.
    fn encoding_in(mut attributes: &str) -> Option<&str> {
        loop {
            let (name, rest) = attributes.split_once('=')?;
            let rest = rest.trim_ascii_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, rest) = rest[1..].split_once(quote)?;
            if name.trim_ascii() == "encoding" {
                return Some(value);
            }
            attributes = rest;
        }
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<Prefixes, E> {
        let read = ready(self.statements(statements));
        let prefixes = read.map(|()| {
            self.reader
                .prefix_declarations()
                .map(|(label, namespace)| {
                    (label.as_str().to_owned(), namespace.as_str().to_owned())
                })
                .collect()
        });
        if let Ok(mut kept) = BUFFERS.lock() {
            *kept = Some(self.reader.into_buffers());
        }
        prefixes
    }

    async fn statements<E: From<ParseError>>(
        &mut self,
        mut statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<(), E> {
        let reader = &mut self.reader;
        let failure = loop {
            match reader.lend_triple().await {
                Ok(Some(lent)) => {
                    let origin = lent.datatype_origin();
                    statements.accept(&lent.triple(), &GraphName::Default, origin, |node| {
                        (lent.blank_node_origin(node) == BlankNodeOrigin::Labelled)
                            .then(|| Cow::Borrowed(node.label()))
                    })?;
                }
                Ok(None) => return Ok(()),
                Err(error) => break error,
            }
        };
        Err(match failure {
            Error::TripleTermLimit { .. } => ParseError::TripleTermNesting {
                limit: TRIPLE_TERM_LIMIT,
            },
            error => ParseError::at(error, reader.error_position()),
        }
        .into())
    }
}

/// Writes RDF/XML.
pub(crate) struct XmlOutput {
    writer: Writer<Vec<u8>>,
}

impl XmlOutput {
    pub(crate) fn new() -> Self {
        Self {
            writer: Writer::new_rdf12(Vec::new(), LENGTH_LIMIT)
                .with_nesting_limit(TRIPLE_TERM_LIMIT)
                .preserving_blank_node_labels(scope()),
        }
    }

    pub(crate) fn write(&mut self, quad: QuadRef<'_>) -> Result<(), WriteError> {
        views::with_triple(quad.into(), |triple| {
            let triple = triple.ok_or_else(|| WriteError::term(quad))?;
            ready(self.writer.write(triple))
                .map_err(|error| WriteError::Unwritable(error.to_string()))
        })
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, WriteError> {
        ready(self.writer.finish()).map_err(|error| WriteError::Unwritable(error.to_string()))
    }
}
