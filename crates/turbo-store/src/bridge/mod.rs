//! `TermBridge`: the store's term encoding to and from rdf-structural-model.
mod extension;
mod from_storage;
mod owned;
mod payload;
mod scope;
mod stored_literal;
mod term_bridge;
mod terms;
mod to_storage;

pub use extension::ExactExtension;
pub use owned::IntoOwnedModel;
pub use payload::ExactPayload;
pub use scope::BlankNodeScope;
pub use term_bridge::TermBridge;
pub use terms::{
    BorrowedGraphName, BorrowedQuad, BorrowedTerm, BorrowedTriple, OwnedGraphName, OwnedQuad,
    OwnedTerm, OwnedTriple,
};
