#![doc = include_str!("../README.md")]

mod codec;
mod error;
mod n3;
mod parser;
mod syntax;
mod writer;

pub use codec::XmlStart;
pub use error::{ParseError, WriteError};
pub use n3::{FormulaStatement, N3Term};
pub use parser::{Declarations, DocumentParser};
pub use rdf_xml_codec::CharacterEncoding;
pub use syntax::{RdfSyntax, UnknownSyntax};
pub use writer::DocumentWriter;
