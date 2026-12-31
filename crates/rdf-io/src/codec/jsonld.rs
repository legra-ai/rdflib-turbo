//! JSON-LD.

use std::num::NonZeroUsize;
use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::QuadRef;
use rdf_jsonld_codec::{
    DecodeError, IntegerForm, JsonLdReader, JsonLdWriter, LossKind, LostData, NoDocumentLoader,
    QuadView, RdfDirection, ReadLimits, ReadOptions, ReaderBuffers, WriteOptions,
};
use turbo_forks::OwnOfProcess;

use super::ready::ready;
use super::statements::Statements;
use super::views::jsonld as views;
use super::{LENGTH_LIMIT, SCOPE};
use crate::{Declarations, DocumentParser, ParseError, WriteError};

/// How many JSON objects and arrays may be open at once. RDFLib reads arrays of
/// 900 levels, lists of 400 (two levels each) and `@json` values of 2,000.
const NESTING_LIMIT: NonZeroUsize = NonZeroUsize::new(2_048).unwrap();

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, its memory budget and what it keeps of its
/// working state.
/// Nobody waits for the lock. A forked child has its own.
pub(super) static BUFFERS: OwnOfProcess<Mutex<Option<ReaderBuffers>>> = OwnOfProcess::new();

fn scope() -> Iri<String> {
    Iri::parse_owned(SCOPE.to_owned()).expect("the constant scope is an IRI")
}

/// One JSON-LD document in memory. A remote context is never loaded: the
/// caller hands documents that need one to RDFLib.
pub(crate) struct JsonLdDocument<'a> {
    reader: JsonLdReader<&'a [u8], NoDocumentLoader>,
    ignored: IgnoredTerms,
}

/// The terms of the document's contexts that have no valid IRI.
#[derive(Default)]
struct IgnoredTerms {
    // bounded: `IgnoredTerms::SHOWN` messages.
    warnings: Vec<String>,
    more: u64,
}

impl IgnoredTerms {
    /// How many terms of one document are named.
    const SHOWN: usize = 5;

    fn add(&mut self, term: &LostData) {
        if self.warnings.len() == Self::SHOWN {
            self.more += 1;
            return;
        }
        let place = term.position().map(|place| format!(" at {place}"));
        self.warnings.push(format!(
            "JSON-LD term {:?}{} is ignored: its definition has no valid IRI",
            term.text(),
            place.unwrap_or_default(),
        ));
    }

    fn into_warnings(mut self) -> Vec<String> {
        if self.more > 0 {
            let more = format!("{} more JSON-LD terms are ignored", self.more);
            self.warnings.push(more);
        }
        self.warnings
    }
}

impl<'a> JsonLdDocument<'a> {
    pub(crate) fn new(parser: &DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        let mut options = ReadOptions::new(scope());
        options.base = parser.base_iri()?;
        options.integers = IntegerForm::Digits;
        // RDFLib takes a term with an expanded definition as a prefix, too.
        options.expanded_term_prefixes = true;
        // RDFLib reads the rest of a document that has a bad term.
        options.ignore_invalid_terms = true;
        // The scope of a context, and null as a datatype, as in RDFLib.
        options.rdflib_scoped_contexts = true;
        options.ignore_null_datatypes = true;
        options.rdf_direction = Some(RdfDirection::DirLangString);
        options.limits = ReadLimits::default()
            .with_max_depth(NESTING_LIMIT)
            .with_max_value_bytes(LENGTH_LIMIT)
            .with_max_item_bytes(LENGTH_LIMIT);
        let buffers = BUFFERS
            .get(Mutex::default)
            .try_lock()
            .ok()
            .and_then(|mut kept| kept.take());
        JsonLdReader::with_buffers(text.as_bytes(), options, buffers.unwrap_or_default())
            .map(|reader| Self {
                reader,
                ignored: IgnoredTerms::default(),
            })
            .map_err(|error| ParseError::Syntax(error.to_string()))
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<Declarations, E> {
        let read = ready(self.statements(statements));
        let declarations = read.map(|()| {
            let mut declarations = Declarations::from(
                self.reader
                    .prefixes()
                    .map(|(prefix, namespace)| (prefix.to_owned(), namespace.to_owned()))
                    .collect::<Vec<_>>(),
            );
            declarations.warnings = self.ignored.into_warnings();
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
        let failure: DecodeError = loop {
            let reader = &mut self.reader;
            match reader.lend_quad().await {
                Ok(Some(lent)) => {
                    let (origin, quad) = (lent.datatype_origin(), lent.quad());
                    statements.accept(quad.triple(), quad.graph(), origin, |node| {
                        lent.document_label(node)
                    })?;
                }
                Ok(None) => return Ok(self.look_at_losses()?),
                Err(error) => break error,
            }
            self.look_at_losses()?;
        };
        Err(ParseError::at(failure, self.reader.error_position()).into())
    }

    /// Refuse the document if a `@base` in it is no IRI: every relative IRI
    /// under it would be left out, and the statements with it. Remember the
    /// terms that are ignored. The codec tells what else JSON-LD leaves out,
    /// which RDFLib leaves out as well.
    fn look_at_losses(&mut self) -> Result<(), ParseError> {
        while let Some(lost) = self.reader.next_loss() {
            match lost.kind() {
                LossKind::InvalidBase => {
                    let reason = format!("invalid @base {:?}", lost.text());
                    return Err(ParseError::at(reason, lost.position()));
                }
                LossKind::InvalidTerm => self.ignored.add(&lost),
                _ => {}
            }
        }
        Ok(())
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
