//! Model term aliases produced and accepted by the bridge.
use rdf_structural_model::{
    GeneralizedGraphName, GeneralizedQuad, GeneralizedTerm, GeneralizedTriple,
};

use super::ExactExtension;

/// A model term borrowing its lexical text from a storage row and the bridge.
pub type BorrowedTerm<'a> = GeneralizedTerm<&'a str, ExactExtension<&'a str>>;
/// A borrowed model triple; generalized, because storage keeps generalized rows.
pub type BorrowedTriple<'a> = GeneralizedTriple<&'a str, ExactExtension<&'a str>>;
/// A borrowed model graph name.
pub type BorrowedGraphName<'a> = GeneralizedGraphName<&'a str, ExactExtension<&'a str>>;
/// A borrowed model quad.
pub type BorrowedQuad<'a> = GeneralizedQuad<&'a str, ExactExtension<&'a str>>;

/// An owned model term.
pub type OwnedTerm = GeneralizedTerm<String, ExactExtension>;
/// An owned model triple.
pub type OwnedTriple = GeneralizedTriple<String, ExactExtension>;
/// An owned model graph name.
pub type OwnedGraphName = GeneralizedGraphName<String, ExactExtension>;
/// An owned model quad.
pub type OwnedQuad = GeneralizedQuad<String, ExactExtension>;
