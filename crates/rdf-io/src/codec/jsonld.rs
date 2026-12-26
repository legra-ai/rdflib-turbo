//! JSON-LD.

use std::num::NonZeroUsize;
use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::QuadRef;
use rdf_jsonld_codec::{
    DecodeError, IntegerForm, JsonLdReader, JsonLdWriter, NoDocumentLoader, QuadView, RdfDirection,
    ReadLimits, ReadOptions, ReaderBuffers, WriteOptions,
};

use super::ready::ready;
use super::statements::Statements;
use super::views::jsonld as views;
use super::{LENGTH_LIMIT, SCOPE};
use crate::parser::Prefixes;
use crate::{DocumentParser, ParseError, WriteError};

/// How many JSON objects and arrays may be open at once. RDFLib reads arrays of
/// 900 levels, lists of 400 (two levels each) and `@json` values of 2,000.
const NESTING_LIMIT: NonZeroUsize = NonZeroUsize::new(2_048).unwrap();

/// The memory that contexts may take for each byte of the document. A term takes
/// some 256 bytes and at least ten in the text, so contexts of any length fit.
/// Text that nested contexts make longer at every level does not.
const CONTEXT_BYTES_PER_BYTE: usize = 32;

/// The memory that contexts may take in any document.
const CONTEXT_BYTES: NonZeroUsize = NonZeroUsize::new(16 << 20).unwrap();

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, its memory budget and what it keeps of its
/// working state.
static BUFFERS: Mutex<Option<ReaderBuffers>> = Mutex::new(None);

fn scope() -> Iri<String> {
    Iri::parse_owned(SCOPE.to_owned()).expect("the constant scope is an IRI")
}

/// One JSON-LD document in memory. A remote context is never loaded: the
/// caller hands documents that need one to RDFLib.
pub(crate) struct JsonLdDocument<'a> {
    reader: JsonLdReader<&'a [u8], NoDocumentLoader>,
}

impl<'a> JsonLdDocument<'a> {
    pub(crate) fn new(parser: &DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        let mut options = ReadOptions::new(scope());
        options.base = parser.base_iri()?;
        options.integers = IntegerForm::Digits;
        // RDFLib takes a term with an expanded definition as a prefix, too.
        options.expanded_term_prefixes = true;
        options.rdf_direction = Some(RdfDirection::DirLangString);
        let context_bytes = text.len().saturating_mul(CONTEXT_BYTES_PER_BYTE);
        options.limits = ReadLimits::default()
            .with_max_depth(NESTING_LIMIT)
            .with_max_value_bytes(LENGTH_LIMIT)
            .with_max_item_bytes(LENGTH_LIMIT)
            .with_max_context_terms(LENGTH_LIMIT)
            .with_max_context_bytes(CONTEXT_BYTES.saturating_add(context_bytes));
        let buffers = BUFFERS.lock().ok().and_then(|mut kept| kept.take());
        JsonLdReader::with_buffers(text.as_bytes(), options, buffers.unwrap_or_default())
            .map(|reader| Self { reader })
            .map_err(|error| ParseError::Syntax(error.to_string()))
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<Prefixes, E> {
        let read = ready(self.statements(statements));
        let prefixes = read.map(|()| {
            self.reader
                .prefixes()
                .map(|(prefix, namespace)| (prefix.to_owned(), namespace.to_owned()))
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
        let failure: DecodeError = loop {
            match reader.lend_quad().await {
                Ok(Some(lent)) => {
                    let (origin, quad) = (lent.datatype_origin(), lent.quad());
                    statements.accept(quad.triple(), quad.graph(), origin, |node| {
                        lent.document_label(node)
                    })?;
                }
                Ok(None) => return Ok(()),
                Err(error) => break error,
            }
        };
        Err(ParseError::at(failure, reader.error_position()).into())
    }
}

/// Writes expanded JSON-LD.
pub(crate) struct JsonLdOutput {
    writer: JsonLdWriter<Vec<u8>>,
}

impl JsonLdOutput {
    pub(crate) fn new() -> Self {
        let options = WriteOptions {
            scope: scope(),
            max_item_bytes: LENGTH_LIMIT.get(),
            use_rdf_type: false,
            use_native_types: false,
            rdf_direction: Some(RdfDirection::DirLangString),
        };
        Self {
            writer: JsonLdWriter::new(Vec::new(), options)
                .grouping_subjects()
                .preserving_blank_node_labels(),
        }
    }

    pub(crate) fn write(&mut self, quad: QuadRef<'_>) -> Result<(), WriteError> {
        views::with_triple(quad.into(), |triple| {
            let view = triple
                .zip(views::graph(quad.graph_name))
                .map(|(triple, graph)| QuadView::new(triple, graph))
                .ok_or_else(|| WriteError::term(quad))?;
            ready(self.writer.write_quad(view))
                .map_err(|error| WriteError::Unwritable(error.to_string()))
        })
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, WriteError> {
        ready(self.writer.finish()).map_err(|error| WriteError::Unwritable(error.to_string()))
    }
}
