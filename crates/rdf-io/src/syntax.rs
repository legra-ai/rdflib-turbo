//! The RDF syntaxes this package reads and writes.

use std::str::FromStr;

/// An RDF document syntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RdfSyntax {
    /// Turtle.
    Turtle,
    /// N-Triples.
    NTriples,
    /// N-Quads.
    NQuads,
    /// TriG.
    TriG,
    /// RDF/XML.
    RdfXml,
    /// Notation3, as far as its statements are RDF.
    N3,
    /// JSON-LD.
    JsonLd,
}

/// A syntax name that RDFLib callers may pass and this package does not know.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Unsupported RDF format: {0}")]
pub struct UnknownSyntax(String);

impl RdfSyntax {
    /// Whether a document in this syntax can name graphs.
    #[must_use]
    pub const fn has_named_graphs(self) -> bool {
        matches!(self, Self::NQuads | Self::TriG | Self::JsonLd)
    }
}

impl FromStr for RdfSyntax {
    type Err = UnknownSyntax;

    /// Resolve an RDFLib format name.
    fn from_str(name: &str) -> Result<Self, UnknownSyntax> {
        match name {
            "turtle" | "ttl" => Ok(Self::Turtle),
            "nt" | "ntriples" => Ok(Self::NTriples),
            "nquads" | "nq" => Ok(Self::NQuads),
            "trig" => Ok(Self::TriG),
            "xml" | "rdfxml" => Ok(Self::RdfXml),
            "n3" => Ok(Self::N3),
            "json-ld" | "jsonld" => Ok(Self::JsonLd),
            _ => Err(UnknownSyntax(name.to_owned())),
        }
    }
}
