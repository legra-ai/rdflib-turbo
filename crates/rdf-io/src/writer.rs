//! Writing one document in memory.

use oxrdf::QuadRef;

use crate::codec::{LineOutput, TurtleOutput, XmlOutput};
use crate::oxigraph_io::OxigraphOutput;
use crate::{RdfSyntax, WriteError};

/// Writes one document, a statement at a time.
#[must_use]
pub struct DocumentWriter {
    syntax: RdfSyntax,
    output: Output,
}

enum Output {
    Line(LineOutput),
    Turtle(Box<TurtleOutput>),
    Xml(Box<XmlOutput>),
    Oxigraph(Box<OxigraphOutput>),
}

impl DocumentWriter {
    /// A writer that keeps blank node labels.
    pub fn new(syntax: RdfSyntax) -> Self {
        Self {
            syntax,
            output: match syntax {
                RdfSyntax::NTriples | RdfSyntax::NQuads => Output::Line(LineOutput::new()),
                RdfSyntax::Turtle | RdfSyntax::TriG | RdfSyntax::N3 => {
                    Output::Turtle(Box::new(TurtleOutput::new()))
                }
                RdfSyntax::RdfXml => Output::Xml(Box::new(XmlOutput::new())),
                RdfSyntax::JsonLd => Output::Oxigraph(Box::new(OxigraphOutput::new(syntax))),
            },
        }
    }

    /// Write one statement.
    ///
    /// # Errors
    ///
    /// A statement that the syntax cannot express.
    pub fn write<'a>(&mut self, quad: impl Into<QuadRef<'a>>) -> Result<(), WriteError> {
        let quad = quad.into();
        if !quad.graph_name.is_default_graph() && !self.syntax.has_named_graphs() {
            return Err(WriteError::NamedGraph);
        }
        match &mut self.output {
            Output::Line(output) => output.write(quad),
            Output::Turtle(output) => output.write(self.syntax, quad),
            Output::Xml(output) => output.write(quad),
            Output::Oxigraph(output) => output.write(quad),
        }
    }

    /// End the document and return its text.
    ///
    /// # Errors
    ///
    /// A document that the syntax cannot end.
    pub fn finish(self) -> Result<String, WriteError> {
        let bytes = match self.output {
            Output::Line(output) => output.finish(),
            Output::Turtle(output) => output.finish()?,
            Output::Xml(output) => output.finish()?,
            Output::Oxigraph(output) => output.finish()?,
        };
        String::from_utf8(bytes).map_err(|error| WriteError::Unwritable(error.to_string()))
    }
}
