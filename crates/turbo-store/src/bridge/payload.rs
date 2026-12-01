//! Read access to an exact extension, owned or borrowed.
use borrow_or_share::Bos;

use super::ExactExtension;

/// An extension payload the bridge can write back to storage.
///
/// Implemented for [`ExactExtension`] values and references, so both owned
/// model terms and their `as_ref()` borrows convert without copying.
pub trait ExactPayload {
    /// The exact lexical form of an explicitly typed `xsd:string` literal.
    fn explicit_string(&self) -> &str;
}

impl<Text: Bos<str> + AsRef<str>> ExactPayload for ExactExtension<Text> {
    fn explicit_string(&self) -> &str {
        self.lexical()
    }
}

impl<Payload: ExactPayload> ExactPayload for &Payload {
    fn explicit_string(&self) -> &str {
        (**self).explicit_string()
    }
}
