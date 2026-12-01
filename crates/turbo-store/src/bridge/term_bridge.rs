//! The bridge value: one store's blank-node scope and the built-in datatypes.
use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, RDF_DIR_LANG_STRING, RDF_LANG_STRING, XSD_STRING};

use super::BlankNodeScope;
use crate::TermBridgeError;

/// Converts between the store's term encoding and rdf-structural-model terms.
///
/// Reads borrow: a [`super::BorrowedTerm`] refers to the lexical text of the
/// storage row (leased dictionary text, ADR 0018) and to this bridge, and is
/// built without copying any lexical payload. Only nested triple terms
/// allocate, for their structural boxes. Lexical forms, datatypes and
/// RDF 1.0 string identity are preserved exactly; nothing is evaluated as a
/// datatype value. Writes ([`TermBridge::storage_quad`]) produce owned storage
/// terms. Until ADR 0079 slice 4, storage term construction lowercases
/// language tags, as it does for every other writer.
#[derive(Debug, Clone)]
pub struct TermBridge {
    scope: BlankNodeScope,
    xsd_string: Iri<&'static str>,
    rdf_lang_string: Iri<&'static str>,
    rdf_dir_lang_string: Iri<&'static str>,
}

impl TermBridge {
    /// A bridge for the store whose blank nodes live in `scope`.
    ///
    /// # Panics
    /// Never: the built-in datatype IRIs are constant absolute IRIs.
    #[must_use]
    pub fn new(scope: BlankNodeScope) -> Self {
        let builtin = |iri| Iri::parse(iri).expect("built-in datatype IRIs are absolute");
        Self {
            scope,
            xsd_string: builtin(XSD_STRING),
            rdf_lang_string: builtin(RDF_LANG_STRING),
            rdf_dir_lang_string: builtin(RDF_DIR_LANG_STRING),
        }
    }

    /// The blank-node scope of this store.
    #[must_use]
    pub const fn scope(&self) -> &BlankNodeScope {
        &self.scope
    }

    pub(super) const fn xsd_string(&self) -> Iri<&'static str> {
        self.xsd_string
    }

    pub(super) const fn rdf_lang_string(&self) -> Iri<&'static str> {
        self.rdf_lang_string
    }

    pub(super) const fn rdf_dir_lang_string(&self) -> Iri<&'static str> {
        self.rdf_dir_lang_string
    }

    /// A stored IRI as a model IRI, refusing anything that is not absolute.
    pub(super) fn iri(text: &str) -> Result<Iri<&str>, TermBridgeError> {
        Iri::parse(text).map_err(|_| TermBridgeError::NotAbsoluteIri {
            iri: text.to_owned(),
        })
    }

    /// A stored blank-node label in this store's scope.
    pub(super) fn blank_node<'a>(
        &'a self,
        label: &'a str,
    ) -> Result<BlankNodeId<&'a str>, TermBridgeError> {
        Ok(BlankNodeId::try_new(self.scope.iri(), label)?)
    }

    /// The storage label of a model blank node, refusing foreign scopes.
    pub(super) fn blank_label<'b, Text>(
        &self,
        blank: &'b BlankNodeId<Text>,
    ) -> Result<&'b str, TermBridgeError>
    where
        Text: borrow_or_share::Bos<str> + AsRef<str>,
    {
        let scope = blank.scope().as_str();
        if self.scope.is(scope) {
            Ok(blank.label())
        } else {
            Err(TermBridgeError::ForeignBlankNodeScope {
                scope: scope.to_owned(),
            })
        }
    }
}
