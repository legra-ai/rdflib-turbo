//! Turtle and TriG.

use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::QuadRef;
use rdf_structural_model::{BlankNodeLabel, DatasetItem};
use rdf_turtle_codec::{
    DatasetItemView, Nesting, QuadView, RdfVersion, ReadError, ReadLimits, ReaderBuffers, Syntax,
    TurtleReader, TurtleWriter,
};
use turbo_forks::OwnOfProcess;

use super::ready::ready;
use super::statements::Statements;
use super::views::turtle as views;
use super::{LENGTH_LIMIT, SCOPE, TRIPLE_TERM_LIMIT};
use crate::parser::Prefixes;
use crate::{DocumentParser, ParseError, RdfSyntax, WriteError};

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, its memory budget and about 30 KiB.
/// Nobody waits for the lock. A forked child has its own.
pub(super) static BUFFERS: OwnOfProcess<Mutex<Option<ReaderBuffers>>> = OwnOfProcess::new();

fn scope() -> Iri<String> {
    Iri::parse_owned(SCOPE.to_owned()).expect("the constant scope is an IRI")
}

/// One Turtle or TriG document in memory.
pub(crate) struct TurtleDocument<'a> {
    reader: TurtleReader<&'a [u8]>,
}

impl<'a> TurtleDocument<'a> {
    pub(crate) fn new(parser: &DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        let base = parser.base_iri()?;
        let buffers = BUFFERS
            .get(Mutex::default)
            .try_lock()
            .ok()
            .and_then(|mut kept| kept.take());
        let mut reader = TurtleReader::with_buffers(
            text.as_bytes(),
            if parser.syntax.has_named_graphs() {
                Syntax::TriG
            } else {
                Syntax::Turtle
            },
            RdfVersion::V12,
            scope(),
            ReadLimits {
                token_bytes: LENGTH_LIMIT,
                prefixes: usize::MAX,
            },
            buffers.unwrap_or_default(),
        )
        // Lists and property lists nest on the heap, so they need no limit.
        .with_nesting_limit(usize::MAX)
        .with_triple_nesting_limit(TRIPLE_TERM_LIMIT);
        if let Some(base) = base {
            reader = reader
                .with_base(base)
                .map_err(|error| ParseError::BaseIri(error.to_string()))?;
        }
        Ok(Self { reader })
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
        if let Ok(mut kept) = BUFFERS.get(Mutex::default).try_lock() {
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
            match reader.lend_item().await {
                Ok(Some(lent)) => {
                    // An empty graph has no statement, and the store no place
                    // for it.
                    if let DatasetItem::Quad(quad) = lent.item() {
                        let origin = lent.datatype_origin();
                        statements.accept(quad.triple(), quad.graph(), origin, |node| {
                            BlankNodeLabel::document_label(node.label())
                        })?;
                    }
                }
                Ok(None) => return Ok(()),
                Err(error) => break error,
            }
        };
        Err(match failure {
            ReadError::NestingLimit {
                nesting: Nesting::Triples,
                limit,
            } => ParseError::TripleTermNesting { limit },
            error => ParseError::at(error, reader.error_position()),
        }
        .into())
    }
}

/// Writes Turtle or TriG. Turtle is also valid N3.
pub(crate) struct TurtleOutput {
    writer: TurtleWriter<Vec<u8>>,
}

impl TurtleOutput {
    pub(crate) fn new() -> Self {
        Self {
            writer: TurtleWriter::new(Vec::new(), scope(), RdfVersion::V12, LENGTH_LIMIT)
                .preserving_blank_node_labels()
                .without_version_announcement(),
        }
    }

    /// Write one statement. The graph of a Turtle document is the default one.
    pub(crate) fn write(&mut self, syntax: RdfSyntax, quad: QuadRef<'_>) -> Result<(), WriteError> {
        views::with_triple(quad.into(), |triple| {
            let triple = triple.ok_or_else(|| WriteError::term(quad))?;
            if syntax.has_named_graphs() {
                let graph = views::graph(quad.graph_name).ok_or_else(|| WriteError::term(quad))?;
                let item = DatasetItemView::Quad(QuadView::new(triple, graph));
                ready(self.writer.write_dataset_item(item))
            } else {
                ready(self.writer.write_triple(triple))
            }
            .map_err(|error| WriteError::Unwritable(error.to_string()))
        })
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, WriteError> {
        ready(self.writer.finish()).map_err(|error| WriteError::Unwritable(error.to_string()))
    }
}
