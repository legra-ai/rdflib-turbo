//! N-Triples and N-Quads.

use std::borrow::Cow;
use std::sync::Mutex;

use iri_rfc3987::Iri;
use oxrdf::{GraphNameRef, QuadRef, TermRef};
use rdf_line_codec::{
    LineEncoder, LineError, LineReader, LineSyntax, QuadView, RdfVersion, ReaderBuffers,
};
use rdf_structural_model::GraphName;
use turbo_forks::OwnOfProcess;

use super::ready::ready;
use super::statements::Statements;
use super::views::line as views;
use super::{LENGTH_LIMIT, SCOPE, TRIPLE_TERM_LIMIT};
use crate::parser::Prefixes;
use crate::{ParseError, RdfSyntax, WriteError};

/// The allocations of the last reader, for the next small document.
/// bounded: one reader's buffers, twice its memory budget at most.
/// Nobody waits for the lock. A forked child has its own.
pub(super) static BUFFERS: OwnOfProcess<Mutex<Option<ReaderBuffers>>> = OwnOfProcess::new();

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
        let buffers = BUFFERS
            .get(Mutex::default)
            .try_lock()
            .ok()
            .and_then(|mut kept| kept.take());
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
        if let Ok(mut kept) = BUFFERS.get(Mutex::default).try_lock() {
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

/// Writes N-Triples or N-Quads.
#[derive(Debug)]
pub(crate) struct LineOutput {
    encoder: LineEncoder,
    lines: Vec<u8>,
}

impl LineOutput {
    pub(crate) fn new() -> Self {
        Self {
            encoder: LineEncoder::preserving_blank_node_labels(
                RdfVersion::V12,
                LENGTH_LIMIT,
                TRIPLE_TERM_LIMIT,
                scope(),
            ),
            lines: Vec::new(),
        }
    }

    /// Write one statement. An N-Triples document has the default graph only.
    pub(crate) fn write(&mut self, quad: QuadRef<'_>) -> Result<(), WriteError> {
        let Self { encoder, lines } = self;
        let start = lines.len();
        let written = views::with_triple(quad.into(), |triple| {
            let view = QuadView::new(triple?, views::graph(quad.graph_name)?);
            encoder.encode_nquad(view, lines).ok()
        });
        if written.is_some() {
            Self::respell(&mut lines[start..], quad)?;
        } else {
            // The store holds what RDFLib accepts, such as a blank node label
            // with a space, or `rdf:langString` without a language. RDFLib
            // writes those as they are, and so does the store's own text.
            use std::io::Write;
            writeln!(self.lines, "{quad} .").map_err(|e| WriteError::Unwritable(e.to_string()))?;
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.lines
    }

    /// Gives the language tag of the last line its capitals back. The codec writes the
    /// canonical form, with the tag in lower case, and RDFLib keeps it as it is.
    ///
    /// A statement has one tag at most: that of its object, or of the innermost triple
    /// term. Its place is counted from the end, because an IRI from a program can have any
    /// text.
    fn respell(line: &mut [u8], quad: QuadRef<'_>) -> Result<(), WriteError> {
        let mut end = " .\n".len()
            + match quad.graph_name {
                GraphNameRef::DefaultGraph => 0,
                GraphNameRef::NamedNode(node) => " <>".len() + node.as_str().len(),
                GraphNameRef::BlankNode(node) => " _:".len() + node.as_str().len(),
            };
        let mut object = quad.object;
        while let TermRef::Triple(triple) = object {
            object = triple.object.as_ref();
            end += " )>>".len();
        }
        let TermRef::Literal(literal) = object else {
            return Ok(());
        };
        let Some(tag) = literal.language_tag().map(|tag| tag.text()) else {
            return Ok(());
        };
        if !tag.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return Ok(());
        }
        if literal.direction().is_some() {
            end += "--ltr".len();
        }
        let written = line
            .len()
            .checked_sub(end + tag.len())
            .and_then(|start| line.get_mut(start..start + tag.len()))
            .filter(|written| written.eq_ignore_ascii_case(tag.as_bytes()))
            .ok_or_else(|| WriteError::Unwritable(format!("{quad} .")))?;
        written.copy_from_slice(tag.as_bytes());
        Ok(())
    }
}
