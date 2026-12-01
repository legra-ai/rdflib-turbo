//! The blank-node scope of one store.
use iri_rfc3987::Iri;
use store_facade_model::StoreIri;

/// The application-assigned scope of every blank node in one store.
///
/// Storage has a single blank-node domain per store; model blank nodes name
/// their domain explicitly. The scope is the store's own IRI, so two stores
/// never share blank-node identity by accident.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlankNodeScope(Iri<String>);

impl BlankNodeScope {
    /// The scope of the store named by `store`.
    #[must_use]
    pub fn of_store(store: &StoreIri) -> Self {
        Self(store.as_iri().clone())
    }

    /// The scope IRI, borrowed.
    #[must_use]
    pub fn iri(&self) -> Iri<&str> {
        self.0.borrow()
    }

    /// Whether `iri` names this scope, by exact IRI text.
    #[must_use]
    pub fn is(&self, iri: &str) -> bool {
        self.0.as_str() == iri
    }
}
