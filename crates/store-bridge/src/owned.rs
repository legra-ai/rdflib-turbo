use iri_rfc3987::Iri;
use oxrdf::{BlankNode, BlankNodeRef, Literal, NamedNode, Term, TermRef};
use rdf_structural_model::{BlankNodeId, GeneralizedTerm, TermView};

use crate::{BridgeError, Budget, ExactExtension, ModelTerm, TermBridge};

impl TermBridge<'_> {
    /// Copy a single native term into shared checked values, within the budget.
    pub fn to_model(&self, term: TermRef<'_>) -> Result<ModelTerm, BridgeError> {
        self.own(term, 0, &mut Budget(self.limits.bytes))
    }

    pub(super) fn own(
        &self,
        term: TermRef<'_>,
        depth: usize,
        budget: &mut Budget,
    ) -> Result<ModelTerm, BridgeError> {
        match self.project(term, depth)? {
            TermView::Iri(iri) => Ok(GeneralizedTerm::Iri(
                Iri::<String>::parse_owned(budget.copy(iri.as_str())?)
                    .map_err(|_| BridgeError::InvalidIri)?,
            )),
            TermView::BlankNode(blank) => Ok(GeneralizedTerm::BlankNode(BlankNodeId::try_new(
                Iri::<String>::parse_owned(budget.copy(blank.scope().as_str())?)
                    .map_err(|_| BridgeError::InvalidIri)?,
                budget.copy(blank.label())?,
            )?)),
            TermView::Literal(literal) => Ok(GeneralizedTerm::Literal(Self::own_literal(
                &literal, budget,
            )?)),
            TermView::Extension(ExactExtension::SimpleString(text)) => Ok(
                GeneralizedTerm::Extension(ExactExtension::SimpleString(budget.copy(text)?)),
            ),
            #[cfg(feature = "rdf-12")]
            TermView::Triple(nested) => self.own_triple(nested, budget),
            #[cfg(not(feature = "rdf-12"))]
            TermView::Triple(_) => unreachable!("native RDF 1.2 is disabled"),
        }
    }

    /// Encode an owned model term. Foreign scopes and unencodable generalized
    /// nested positions fail explicitly; no labels or values are rewritten.
    pub fn to_native(&self, term: &ModelTerm) -> Result<Term, BridgeError> {
        self.encode(term, 0, &mut Budget(self.limits.bytes))
    }

    pub(super) fn encode(
        &self,
        term: &ModelTerm,
        depth: usize,
        budget: &mut Budget,
    ) -> Result<Term, BridgeError> {
        match term {
            GeneralizedTerm::Iri(iri) => {
                Ok(NamedNode::new_unchecked(budget.copy(iri.as_str())?).into())
            }
            GeneralizedTerm::BlankNode(blank) => {
                if blank.scope().as_str() != self.scope.as_str() {
                    return Err(BridgeError::ForeignBlankScope);
                }
                BlankNodeRef::new(blank.label()).map_err(|_| BridgeError::InvalidBlankLabel)?;
                Ok(BlankNode::new_unchecked(budget.copy(blank.label())?).into())
            }
            GeneralizedTerm::Literal(literal) => Ok(Self::native_literal(literal, budget)?.into()),
            GeneralizedTerm::Extension(ExactExtension::SimpleString(text)) => {
                Ok(Literal::new_simple_literal(budget.copy(text)?).into())
            }
            GeneralizedTerm::Triple(triple) => {
                self.check_depth(depth + 1)?;
                #[cfg(feature = "rdf-12")]
                {
                    self.encode_triple(triple, depth + 1, budget)
                }
                #[cfg(not(feature = "rdf-12"))]
                {
                    let _ = triple;
                    Err(BridgeError::Rdf12Disabled)
                }
            }
        }
    }
}
