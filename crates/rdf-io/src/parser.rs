//! Reading one document in memory.

use iri_rfc3987::Iri;
use oxrdf::{GraphName, QuadRef};

use crate::codec::{JsonLdDocument, LineDocument, Statements, TurtleDocument, XmlDocument};
use crate::n3::N3Document;
use crate::{ParseError, RdfSyntax};

/// The prefixes that a document declares, with their namespaces.
pub(crate) type Prefixes = Vec<(String, String)>;

/// Reads one document in memory, a statement at a time.
#[derive(Debug, Clone)]
#[must_use]
pub struct DocumentParser<'a> {
    pub(crate) syntax: RdfSyntax,
    pub(crate) base: Option<&'a str>,
    pub(crate) default_graph: GraphName,
    pub(crate) named_graphs: bool,
    pub(crate) formulas: bool,
    pub(crate) rename_blank_nodes: bool,
}

impl<'a> DocumentParser<'a> {
    /// A parser that keeps blank node labels and accepts named graphs.
    pub const fn new(syntax: RdfSyntax) -> Self {
        Self {
            syntax,
            base: None,
            default_graph: GraphName::DefaultGraph,
            named_graphs: true,
            formulas: true,
            rename_blank_nodes: false,
        }
    }

    /// Resolve relative IRI references against `base`. N-Triples and N-Quads
    /// have none and ignore it.
    pub const fn with_base_iri(mut self, base: Option<&'a str>) -> Self {
        self.base = base;
        self
    }

    /// Put the statements of the default graph in `graph`.
    pub fn with_default_graph(mut self, graph: GraphName) -> Self {
        self.default_graph = graph;
        self
    }

    /// Refuse statements in a named graph.
    pub const fn without_named_graphs(mut self) -> Self {
        self.named_graphs = false;
        self
    }

    /// Refuse an N3 formula that has statements. The caller keeps one graph and
    /// has no place for them. Other syntaxes have no formulas and ignore it.
    pub const fn without_formulas(mut self) -> Self {
        self.formulas = false;
        self
    }

    /// Give every blank node an identity that no other document has.
    pub const fn rename_blank_nodes(mut self) -> Self {
        self.rename_blank_nodes = true;
        self
    }

    /// The base IRI, checked.
    pub(crate) fn base_iri(&self) -> Result<Option<Iri<String>>, ParseError> {
        self.base
            .map(|base| {
                Iri::parse_owned(base.to_owned())
                    .map_err(|(error, _)| ParseError::BaseIri(error.to_string()))
            })
            .transpose()
    }

    /// Hand each statement of `text` to `sink`, in document order, and return
    /// the prefixes that the document declares.
    ///
    /// # Errors
    ///
    /// The first error of the document or of `sink`. The statements before it
    /// have been handed over: a caller that needs all or nothing stages them.
    pub fn parse<E: From<ParseError>>(
        self,
        text: &str,
        sink: impl FnMut(QuadRef<'_>) -> Result<(), E>,
    ) -> Result<Prefixes, E> {
        match self.syntax {
            RdfSyntax::N3 => N3Document::new(&self, text)?.read(sink),
            RdfSyntax::NTriples | RdfSyntax::NQuads => {
                LineDocument::new(self.syntax, text).read(Statements::new(&self, sink))
            }
            RdfSyntax::Turtle | RdfSyntax::TriG => {
                TurtleDocument::new(&self, text)?.read(Statements::new(&self, sink))
            }
            RdfSyntax::RdfXml => XmlDocument::new(&self, text)?.read(Statements::new(&self, sink)),
            RdfSyntax::JsonLd => {
                JsonLdDocument::new(&self, text)?.read(Statements::new(&self, sink))
            }
        }
    }
}
