//! N-Triples and N-Quads.

use std::borrow::Cow;
use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::QuadRef;
use rdf_line_codec::{LineError, LineReader, LineSyntax, RdfVersion, ReaderBuffers};
use rdf_structural_model::GraphName;

use super::ready::ready;
use super::statements::Statements;
use super::{LENGTH_LIMIT, SCOPE, TRIPLE_TERM_LIMIT};
use crate::parser::Prefixes;
use crate::{ParseError, RdfSyntax};

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, twice its memory budget at most.
static BUFFERS: Mutex<Option<ReaderBuffers>> = Mutex::new(None);

fn scope() -> Iri<String> {
    Iri::parse_owned(SCOPE.to_owned()).expect("the constant scope is an IRI")
}

/// One N-Triples or N-Quads document in memory.
pub(crate) struct LineDocument<'a> {
    reader: LineReader<&'a [u8]>,
    quads: bool,
}

impl<'a> LineDocument<'a> {
    pub(crate) fn new(syntax: RdfSyntax, text: &'a str) -> Self {
        let buffers = BUFFERS.lock().ok().and_then(|mut kept| kept.take());
        Self {
            reader: LineReader::with_buffers(
                text.as_bytes(),
                LENGTH_LIMIT,
                LineSyntax::new(scope(), RdfVersion::V12, TRIPLE_TERM_LIMIT),
                buffers.unwrap_or_default(),
            ),
            quads: syntax.has_named_graphs(),
        }
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<Prefixes, E> {
        let read = ready(self.statements(statements));
        if let Ok(mut kept) = BUFFERS.lock() {
            *kept = Some(self.reader.into_buffers());
        }
        // Neither syntax has prefixes.
        read.map(|()| Vec::new())
    }

    async fn statements<E: From<ParseError>>(
        &mut self,
        mut statements: Statements<'_, impl FnMut(QuadRef<'_>) -> Result<(), E>>,
    ) -> Result<(), E> {
        let reader = &mut self.reader;
        let failure = if self.quads {
            loop {
                match reader.lend_nquad().await {
                    Ok(Some(lent)) => {
                        let (origin, quad) = (lent.datatype_origin(), lent.statement());
                        statements.accept(quad.triple(), quad.graph(), origin, |node| {
                            Some(Cow::Borrowed(node.label()))
                        })?;
                    }
                    Ok(None) => return Ok(()),
                    Err(error) => break error,
                }
            }
        } else {
            loop {
                match reader.lend_ntriple().await {
                    Ok(Some(lent)) => {
                        let origin = lent.datatype_origin();
                        statements.accept(
                            lent.statement(),
                            &GraphName::Default,
                            origin,
                            |node| Some(Cow::Borrowed(node.label())),
                        )?;
                    }
                    Ok(None) => return Ok(()),
                    Err(error) => break error,
                }
            }
        };
        Err(match failure {
            LineError::NestingLimit { limit } => ParseError::TripleTermNesting { limit },
            error => ParseError::at(error, reader.error_position()),
        }
        .into())
    }
}
