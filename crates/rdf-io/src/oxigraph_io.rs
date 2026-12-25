//! The syntaxes that Oxigraph still reads and writes. This module shrinks as
//! each moves to its codec, and goes with the last of them (ADR 0093).

use oxigraph::io::{RdfFormat, RdfParser, RdfSerializer, SliceQuadParser, WriterQuadSerializer};
use oxrdf::QuadRef;

use crate::parser::Prefixes;
use crate::{DocumentParser, ParseError, RdfSyntax, WriteError};

impl RdfSyntax {
    fn oxigraph(self) -> RdfFormat {
        match self {
            Self::Turtle => RdfFormat::Turtle,
            Self::NTriples => RdfFormat::NTriples,
            Self::NQuads => RdfFormat::NQuads,
            Self::TriG => RdfFormat::TriG,
            Self::RdfXml => RdfFormat::RdfXml,
            Self::N3 => RdfFormat::N3,
            Self::JsonLd => RdfFormat::JsonLd {
                profile: Default::default(),
            },
        }
    }
}

/// One document in memory, read by Oxigraph.
pub(crate) struct OxigraphDocument<'a>(SliceQuadParser<'a>);

impl<'a> OxigraphDocument<'a> {
    pub(crate) fn new(parser: &DocumentParser<'_>, text: &'a str) -> Result<Self, ParseError> {
        let mut oxigraph = RdfParser::from_format(parser.syntax.oxigraph())
            .with_default_graph(parser.default_graph.clone());
        if parser.rename_blank_nodes {
            oxigraph = oxigraph.rename_blank_nodes();
        }
        if !parser.named_graphs {
            oxigraph = oxigraph.without_named_graphs();
        }
        if let Some(base) = parser.base {
            oxigraph = oxigraph
                .with_base_iri(base)
                .map_err(|error| ParseError::BaseIri(error.to_string()))?;
        }
        Ok(Self(oxigraph.for_slice(text)))
    }

    pub(crate) fn read<E: From<ParseError>>(
        mut self,
        mut sink: impl FnMut(QuadRef<'_>) -> Result<(), E>,
    ) -> Result<Prefixes, E> {
        for quad in self.0.by_ref() {
            let quad = quad.map_err(|error| ParseError::Syntax(error.to_string()))?;
            sink(quad.as_ref())?;
        }
        Ok(self
            .0
            .prefixes()
            .map(|(prefix, namespace)| (prefix.to_owned(), namespace.to_owned()))
            .collect())
    }
}

/// Writes a document with Oxigraph.
pub(crate) struct OxigraphOutput(WriterQuadSerializer<Vec<u8>>);

impl OxigraphOutput {
    pub(crate) fn new(syntax: RdfSyntax) -> Self {
        Self(RdfSerializer::from_format(syntax.oxigraph()).for_writer(Vec::new()))
    }

    pub(crate) fn write(&mut self, quad: QuadRef<'_>) -> Result<(), WriteError> {
        self.0
            .serialize_quad(quad)
            .map_err(|error| WriteError::Unwritable(error.to_string()))
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, WriteError> {
        self.0
            .finish()
            .map_err(|error| WriteError::Unwritable(error.to_string()))
    }
}
