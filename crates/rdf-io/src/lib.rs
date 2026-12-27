#![doc = include_str!("../README.md")]

mod codec;
mod error;
mod n3;
mod parser;
mod syntax;
mod writer;

pub use error::{ParseError, WriteError};
pub use parser::{Declarations, DocumentParser};
pub use syntax::{RdfSyntax, UnknownSyntax};
pub use writer::DocumentWriter;
