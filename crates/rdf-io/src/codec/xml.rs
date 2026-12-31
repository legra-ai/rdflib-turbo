//! RDF/XML.

use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::QuadRef;
use rdf_structural_model::{BlankNodeLabel, GraphName};
use rdf_xml_codec::{
    CharacterEncoding, Config, Error, LossKind, RdfXmlReader, ReaderBuffers, Writer, XmlLiteralMode,
};
use turbo_forks::OwnOfProcess;

use super::ready::ready;
use super::statements::Statements;
use super::views::xml as views;
use super::warnings::Warnings;
use super::xml_start::XmlStart;
use super::{LENGTH_LIMIT, SCOPE, TRIPLE_TERM_LIMIT};
use crate::{Declarations, DocumentParser, ParseError, WriteError};

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, its memory budget and what it keeps of its
/// working state.
/// Nobody waits for the lock. A forked child has its own.
pub(super) static BUFFERS: OwnOfProcess<Mutex<Option<ReaderBuffers>>> = OwnOfProcess::new();

fn scope() -> Iri<String> {
    Iri::parse_owned(SCOPE.to_owned()).expect("the constant scope is an IRI")
}

/// One RDF/XML document in memory.
pub(crate) struct XmlDocument<'a> {
    bytes: &'a [u8],
    reader: RdfXmlReader<&'a [u8]>,
    ignored: Ignored,
}

/// What is not read, but told, because RDF/XML 1.2 needs something for it that is
/// not there. What else the codec tells, RDFLib leaves out as well.
struct Ignored {
    properties: Warnings,
    directions: Warnings,
}

impl Ignored {
    const fn new() -> Self {
        Self {
            properties: Warnings::new("RDF/XML property", "RDF/XML properties"),
            directions: Warnings::new("RDF/XML direction", "RDF/XML directions"),
        }
    }

    fn look_at(&mut self, reader: &mut RdfXmlReader<&[u8]>) {
        while let Some(lost) = reader.next_loss() {
            let (warnings, reason) = match lost.kind() {
                LossKind::TripleTerm => (
                    &mut self.properties,
                    "rdf:parseType=\"Triple\" needs rdf:version=\"1.2\" around it",
                ),
                LossKind::Direction => (
                    &mut self.directions,
                    "its:dir needs rdf:version=\"1.2\" around it",
                ),
                LossKind::DirectionWithoutLanguage => {
                    (&mut self.directions, "its literal has no language")
                }
                _ => continue,
            };
            warnings.add(lost.text(), Some(lost.position()), reason);
        }
    }

    fn into_warnings(mut self, reader: &RdfXmlReader<&[u8]>) -> Vec<String> {
        // The codec keeps only some of what is lost at one place, but counts all.
        self.properties
            .count(reader.losses_of(LossKind::TripleTerm));
        self.directions.count(
            reader.losses_of(LossKind::Direction)
                + reader.losses_of(LossKind::DirectionWithoutLanguage),
        );
        let mut warnings = self.properties.finish();
        warnings.append(&mut self.directions.finish());
        warnings
    }
}

impl<'a> XmlDocument<'a> {
    /// A document that is already decoded, whatever its XML declaration says.
    pub(crate) fn from_text(
        parser: &DocumentParser<'_>,
        text: &'a str,
    ) -> Result<Self, ParseError> {
        XmlStart::new(text.as_bytes()).check_ignored_name()?;
        // `RdfXmlReader::from_text` reads the same, but takes no buffers.
        Self::new(parser, text.as_bytes(), Some(CharacterEncoding::UTF_8))
    }

    /// A document as it was stored or sent.
    pub(crate) fn from_bytes(
        parser: &DocumentParser<'_>,
        bytes: &'a [u8],
    ) -> Result<Self, ParseError> {
        let start = XmlStart::new(bytes);
        if parser.encoding.is_some() {
            start.check_ignored_name()?;
        }
        let encoding = start.encoding(parser.encoding);
        Self::new(parser, bytes, encoding)
    }

    fn new(
        parser: &DocumentParser<'_>,
        bytes: &'a [u8],
        encoding: Option<CharacterEncoding>,
    ) -> Result<Self, ParseError> {
        let mut config = match parser.base_iri()? {
            Some(base) => Config::new(scope(), base, LENGTH_LIMIT),
            None => Config::without_base(scope(), LENGTH_LIMIT),
        }
        .with_state_limits(LENGTH_LIMIT, LENGTH_LIMIT)
        .with_max_depth(LENGTH_LIMIT)
        .with_declared_prefixes(LENGTH_LIMIT)
        // The text nearest to RDFLib's, whatever the default of the codec is.
        .with_xml_literals(XmlLiteralMode::ExclusiveCanonical);
        if let Some(encoding) = encoding {
            config = config.with_encoding(encoding);
        }
        let buffers = BUFFERS
            .get(Mutex::default)
            .try_lock()
            .ok()
            .and_then(|mut kept| kept.take());
        Ok(Self {
            bytes,
            reader: RdfXmlReader::with_buffers(bytes, config, buffers.unwrap_or_default()),
            ignored: Ignored::new(),
        })
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<Declarations, E> {
        let read = ready(self.statements(statements));
        let declarations = read.map(|()| {
            let prefixes = self.reader.prefix_declarations();
            let mut declarations = Declarations::from(
                prefixes
                    .map(|(label, namespace)| {
                        (label.as_str().to_owned(), namespace.as_str().to_owned())
                    })
                    .collect::<Vec<_>>(),
            );
            declarations.warnings = self.ignored.into_warnings(&self.reader);
            declarations
        });
        if let Ok(mut kept) = BUFFERS.get(Mutex::default).try_lock() {
            *kept = Some(self.reader.into_buffers());
        }
        declarations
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
                        BlankNodeLabel::document_label(node.label())
                    })?;
                }
                Ok(None) => {
                    self.ignored.look_at(reader);
                    return Ok(());
                }
                Err(error) => break error,
            }
            self.ignored.look_at(reader);
        };
        if reader.encoding() == Some(CharacterEncoding::UTF_8)
            && let Err(invalid) = ParseError::check_utf_8(self.bytes)
        {
            return Err(invalid.into());
        }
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
