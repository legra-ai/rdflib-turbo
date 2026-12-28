//! Reading one document in memory.

use iri_rfc3987::Iri;
use oxrdf::{GeneralizedQuadRef, GraphName, NamedOrBlankNodeRef, QuadRef, TermRef};
use rdf_xml_codec::CharacterEncoding;

use crate::codec::{
    JsonLdDocument, LineDocument, N3Document, Statements, TurtleDocument, XmlDocument,
};
use crate::{FormulaStatement, ParseError, RdfSyntax};

/// The prefixes that a document declares, with their namespaces.
pub(crate) type Prefixes = Vec<(String, String)>;

/// What a document says besides its statements.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Declarations {
    /// The prefixes that it declares, with their namespaces.
    pub prefixes: Vec<(String, String)>,
    /// What was ignored in it, for the caller's log: a few messages.
    pub warnings: Vec<String>,
}

impl From<Prefixes> for Declarations {
    fn from(prefixes: Prefixes) -> Self {
        Self {
            prefixes,
            warnings: Vec::new(),
        }
    }
}

/// Reads one document in memory, a statement at a time.
#[derive(Debug, Clone)]
#[must_use]
pub struct DocumentParser<'a> {
    pub(crate) syntax: RdfSyntax,
    pub(crate) base: Option<&'a str>,
    pub(crate) default_graph: GraphName,
    pub(crate) named_graphs: bool,
    pub(crate) skip_formulas: bool,
    pub(crate) rename_blank_nodes: bool,
    pub(crate) encoding: Option<CharacterEncoding>,
}

impl<'a> DocumentParser<'a> {
    /// A parser that keeps blank node labels and accepts named graphs.
    pub const fn new(syntax: RdfSyntax) -> Self {
        Self {
            syntax,
            base: None,
            default_graph: GraphName::DefaultGraph,
            named_graphs: true,
            skip_formulas: false,
            rename_blank_nodes: false,
            encoding: None,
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

    /// Read an N3 formula as a blank node, without its statements: they are no
    /// facts. For a reader that needs the facts only. Other syntaxes have no
    /// formulas and ignore it.
    pub const fn without_formula_statements(mut self) -> Self {
        self.skip_formulas = true;
        self
    }

    /// Give every blank node an identity that no other document has.
    pub const fn rename_blank_nodes(mut self) -> Self {
        self.rename_blank_nodes = true;
        self
    }

    /// Read the bytes of an RDF/XML document in `encoding`, which is known from
    /// outside it, instead of the one that its XML declaration names. A byte
    /// order mark outranks both. Text and other syntaxes ignore it.
    pub const fn with_encoding(mut self, encoding: Option<CharacterEncoding>) -> Self {
        self.encoding = encoding;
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
    /// what else the document declares.
    ///
    /// # Errors
    ///
    /// The first error of the document or of `sink`, or an N3 statement that
    /// is not RDF: see [`Self::parse_generalized`] and [`Self::parse_formulas`]. The statements before it
    /// have been handed over: a caller that needs all or nothing stages them.
    pub fn parse<E: From<ParseError>>(
        self,
        text: &str,
        mut sink: impl FnMut(QuadRef<'_>) -> Result<(), E>,
    ) -> Result<Declarations, E> {
        let prefixes = match self.syntax {
            RdfSyntax::N3 => N3Document::new(&self, text)?.read(|quad| sink(Self::narrow(quad)?)),
            RdfSyntax::NTriples | RdfSyntax::NQuads => {
                LineDocument::new(self.syntax, text).read(Statements::new(&self, sink))
            }
            RdfSyntax::Turtle | RdfSyntax::TriG => {
                TurtleDocument::new(&self, text)?.read(Statements::new(&self, sink))
            }
            RdfSyntax::RdfXml => {
                XmlDocument::from_text(&self, text)?.read(Statements::new(&self, sink))
            }
            RdfSyntax::JsonLd => {
                return JsonLdDocument::new(&self, text)?.read(Statements::new(&self, sink));
            }
        }?;
        Ok(prefixes.into())
    }

    /// As [`Self::parse`], for the bytes of a document as they were stored or
    /// sent. RDF/XML is read in the encoding that it is in, every other syntax
    /// in UTF-8.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`]. Bytes that are wrong in the document's encoding are
    /// an error, never replaced.
    pub fn parse_bytes<E: From<ParseError>>(
        self,
        document: &[u8],
        sink: impl FnMut(QuadRef<'_>) -> Result<(), E>,
    ) -> Result<Declarations, E> {
        if self.syntax != RdfSyntax::RdfXml {
            return self.parse(ParseError::check_utf_8(document)?, sink);
        }
        let read = XmlDocument::from_bytes(&self, document)?.read(Statements::new(&self, sink))?;
        Ok(read.into())
    }

    /// As [`Self::parse`], also for the N3 statements that RDF does not allow
    /// but RDFLib does: a literal as the subject, and a literal or a blank node
    /// as the predicate.
    ///
    /// # Errors
    ///
    /// The first error of the document or of `sink`.
    pub fn parse_generalized<E: From<ParseError>>(
        self,
        text: &str,
        mut sink: impl FnMut(GeneralizedQuadRef<'_>) -> Result<(), E>,
    ) -> Result<Declarations, E> {
        if self.syntax == RdfSyntax::N3 {
            Ok(N3Document::new(&self, text)?.read(sink)?.into())
        } else {
            self.parse(text, |quad| sink(quad.into()))
        }
    }

    /// Hand each statement of the N3 document `text` to `sink`, with its
    /// formulas and variables. Return the number of formulas too, which are
    /// numbered from one in the order in which they open.
    ///
    /// # Errors
    ///
    /// The first error of the document or of `sink`.
    pub fn parse_formulas<E: From<ParseError>>(
        self,
        text: &str,
        sink: impl FnMut(FormulaStatement<'_>) -> Result<(), E>,
    ) -> Result<(Declarations, u64), E> {
        let (prefixes, formulas) = N3Document::new(&self, text)?.read_formulas(sink)?;
        Ok((prefixes.into(), formulas))
    }

    fn narrow(quad: GeneralizedQuadRef<'_>) -> Result<QuadRef<'_>, ParseError> {
        let subject: NamedOrBlankNodeRef<'_> = match quad.subject {
            TermRef::NamedNode(node) => node.into(),
            TermRef::BlankNode(node) => node.into(),
            _ => return Err(ParseError::misplaced("literals", "subjects")),
        };
        let predicate = match quad.predicate {
            TermRef::NamedNode(node) => node,
            TermRef::BlankNode(_) => {
                return Err(ParseError::misplaced("blank nodes", "predicates"));
            }
            _ => return Err(ParseError::misplaced("literals", "predicates")),
        };
        Ok(QuadRef::new(
            subject,
            predicate,
            quad.object,
            quad.graph_name,
        ))
    }
}
