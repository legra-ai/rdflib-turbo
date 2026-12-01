//! Borrowed reads: storage terms to model terms without copying lexical text.
use oxigraph::model::{GeneralizedQuadRef, GraphNameRef, TermRef};
use oxigraph::store::{LexicalGraphName, LexicalQuad, LexicalTerm};
use rdf_structural_model::GeneralizedTriple;

use super::stored_literal::StoredLiteral;
use super::{BorrowedGraphName, BorrowedQuad, BorrowedTerm, TermBridge};
use crate::TermBridgeError;

impl TermBridge {
    /// Borrow a leased storage term as a model term.
    ///
    /// # Errors
    /// [`TermBridgeError`] when the stored term has no model form, such as a
    /// relative IRI; the term is never dropped or rewritten.
    pub fn borrow_lexical_term<'a>(
        &'a self,
        term: &'a LexicalTerm,
    ) -> Result<BorrowedTerm<'a>, TermBridgeError> {
        match term {
            LexicalTerm::NamedNode(iri) => Ok(BorrowedTerm::Iri(Self::iri(iri.as_str())?)),
            LexicalTerm::BlankNode(label) => {
                Ok(BorrowedTerm::BlankNode(self.blank_node(label.as_str())?))
            }
            LexicalTerm::Literal {
                value,
                datatype,
                language,
                #[cfg(feature = "rdf-12")]
                direction,
            } => StoredLiteral::new(
                value.as_str(),
                datatype.as_ref().map(oxigraph::store::TermText::as_str),
                language.as_ref().map(oxigraph::store::TermText::as_str),
                #[cfg(feature = "rdf-12")]
                direction.map(StoredLiteral::model_direction),
                #[cfg(not(feature = "rdf-12"))]
                None,
            )
            .term(self),
            #[cfg(feature = "rdf-12")]
            LexicalTerm::Triple(triple) => {
                let [subject, predicate, object] = triple.as_ref();
                Ok(BorrowedTerm::Triple(Box::new(GeneralizedTriple::new(
                    self.borrow_lexical_term(subject)?,
                    self.borrow_lexical_term(predicate)?,
                    self.borrow_lexical_term(object)?,
                ))))
            }
        }
    }

    /// Borrow a leased storage graph name as a model graph name.
    ///
    /// # Errors
    /// [`TermBridgeError`] when the stored name has no model form.
    pub fn borrow_lexical_graph_name<'a>(
        &'a self,
        graph: &'a LexicalGraphName,
    ) -> Result<BorrowedGraphName<'a>, TermBridgeError> {
        Ok(match graph {
            LexicalGraphName::DefaultGraph => BorrowedGraphName::Default,
            LexicalGraphName::NamedNode(iri) => {
                BorrowedGraphName::Term(BorrowedTerm::Iri(Self::iri(iri.as_str())?))
            }
            LexicalGraphName::BlankNode(label) => {
                BorrowedGraphName::Term(BorrowedTerm::BlankNode(self.blank_node(label.as_str())?))
            }
        })
    }

    /// Borrow a leased storage row as a model quad.
    ///
    /// # Errors
    /// [`TermBridgeError`] when any position has no model form.
    pub fn borrow_lexical_quad<'a>(
        &'a self,
        quad: &'a LexicalQuad,
    ) -> Result<BorrowedQuad<'a>, TermBridgeError> {
        Ok(BorrowedQuad::new(
            GeneralizedTriple::new(
                self.borrow_lexical_term(&quad.subject)?,
                self.borrow_lexical_term(&quad.predicate)?,
                self.borrow_lexical_term(&quad.object)?,
            ),
            self.borrow_lexical_graph_name(&quad.graph_name)?,
        ))
    }

    /// Borrow a storage-model term (the `oxrdf` encoding) as a model term.
    ///
    /// # Errors
    /// [`TermBridgeError`] when the term has no model form.
    pub fn borrow_term<'a>(
        &'a self,
        term: TermRef<'a>,
    ) -> Result<BorrowedTerm<'a>, TermBridgeError> {
        match term {
            TermRef::NamedNode(iri) => Ok(BorrowedTerm::Iri(Self::iri(iri.as_str())?)),
            TermRef::BlankNode(blank) => {
                Ok(BorrowedTerm::BlankNode(self.blank_node(blank.as_str())?))
            }
            TermRef::Literal(literal) => StoredLiteral::of(literal).term(self),
            #[cfg(feature = "rdf-12")]
            TermRef::Triple(triple) => Ok(BorrowedTerm::Triple(Box::new(GeneralizedTriple::new(
                self.borrow_term(triple.subject.as_ref().into())?,
                self.borrow_term(triple.predicate.as_ref().into())?,
                self.borrow_term(triple.object.as_ref())?,
            )))),
        }
    }

    /// Borrow a storage-model graph name as a model graph name.
    ///
    /// # Errors
    /// [`TermBridgeError`] when the name has no model form.
    pub fn borrow_graph_name<'a>(
        &'a self,
        graph: GraphNameRef<'a>,
    ) -> Result<BorrowedGraphName<'a>, TermBridgeError> {
        Ok(match graph {
            GraphNameRef::DefaultGraph => BorrowedGraphName::Default,
            GraphNameRef::NamedNode(iri) => {
                BorrowedGraphName::Term(BorrowedTerm::Iri(Self::iri(iri.as_str())?))
            }
            GraphNameRef::BlankNode(blank) => {
                BorrowedGraphName::Term(BorrowedTerm::BlankNode(self.blank_node(blank.as_str())?))
            }
        })
    }

    /// Borrow a generalized storage-model quad as a model quad.
    ///
    /// # Errors
    /// [`TermBridgeError`] when any position has no model form.
    pub fn borrow_quad<'a>(
        &'a self,
        quad: GeneralizedQuadRef<'a>,
    ) -> Result<BorrowedQuad<'a>, TermBridgeError> {
        Ok(BorrowedQuad::new(
            GeneralizedTriple::new(
                self.borrow_term(quad.subject)?,
                self.borrow_term(quad.predicate)?,
                self.borrow_term(quad.object)?,
            ),
            self.borrow_graph_name(quad.graph_name)?,
        ))
    }
}
