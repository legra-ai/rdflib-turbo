#![doc = include_str!("../README.md")]

mod codec;
mod error;
mod n3;
mod oxigraph_io;
mod parser;
mod syntax;
mod writer;

pub use error::{ParseError, WriteError};
pub use parser::DocumentParser;
pub use syntax::{RdfSyntax, UnknownSyntax};
pub use writer::DocumentWriter;
