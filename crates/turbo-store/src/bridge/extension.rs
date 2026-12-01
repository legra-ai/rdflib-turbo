//! The one storage identity the RDF 1.2 model has no standard term for.
use borrow_or_share::Bos;

/// A typed model extension preserving RDF 1.0 string identity.
///
/// RDFLib, and the store with `rdf-10-string-identity`, keep
/// `"a"^^xsd:string` distinct from the simple literal `"a"`. RDF 1.1 and
/// rdf-structural-model identify the two, so the explicitly typed spelling
/// travels as this extension instead of being merged into the simple literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ExactExtension<Text: Bos<str> + AsRef<str> = String> {
    /// A literal written with an explicit `xsd:string` datatype; the text is
    /// its exact lexical form.
    ExplicitString(Text),
}

impl<Text: Bos<str> + AsRef<str>> ExactExtension<Text> {
    /// The exact lexical form carried by this extension.
    #[must_use]
    pub fn lexical(&self) -> &str {
        match self {
            Self::ExplicitString(lexical) => lexical.as_ref(),
        }
    }

    /// Borrow the payload without copying it.
    #[must_use]
    pub fn as_ref(&self) -> ExactExtension<&str> {
        ExactExtension::ExplicitString(self.lexical())
    }
}

impl ExactExtension<&str> {
    /// Copy the borrowed payload into an owned extension.
    #[must_use]
    pub fn into_owned(self) -> ExactExtension {
        ExactExtension::ExplicitString(self.lexical().to_owned())
    }
}
