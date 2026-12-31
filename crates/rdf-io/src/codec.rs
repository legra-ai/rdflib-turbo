//! The published codecs, behind the store's own terms.

mod blank_nodes;
mod jsonld;
#[cfg(test)]
mod kept_buffers_tests;
mod line;
mod n3;
mod ready;
mod statements;
mod turtle;
mod views;
mod warnings;
mod xml;
mod xml_literal;
mod xml_start;

pub(crate) use jsonld::{JsonLdDocument, JsonLdOutput};
pub(crate) use line::{LineDocument, LineOutput};
pub(crate) use n3::N3Document;
pub(crate) use statements::Statements;
pub(crate) use turtle::{TurtleDocument, TurtleOutput};
pub(crate) use xml::{XmlDocument, XmlOutput};
pub use xml_start::XmlStart;

use std::num::NonZeroUsize;

use rdf_structural_model::MAX_TRIPLE_TERM_DEPTH;

/// The one blank node scope: identities are made apart after reading, and
/// labels are the caller's when writing.
const SCOPE: &str = "urn:x-rdflib-turbo:document";
/// The longest term or statement. The document is in memory already, so its
/// own length is the bound; the shift leaves the codecs room to multiply.
const LENGTH_LIMIT: NonZeroUsize = NonZeroUsize::new(usize::MAX >> 8).unwrap();
/// How deep triple terms may nest.
const TRIPLE_TERM_LIMIT: usize = MAX_TRIPLE_TERM_DEPTH.get();
