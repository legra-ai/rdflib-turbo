//! Exact scans and membership over one consistent view.
use oxigraph::model::GeneralizedQuadRef;
use oxigraph::store::LexicalQuad;

use super::QuadPattern;
use crate::StoreError;

/// Exact quad scans and membership tests over one consistent view.
///
/// Implementations are static (generic, never `dyn`) so hot paths
/// monomorphize. Rows lease their lexical text from the view (ADR 0018) and
/// convert to model terms through [`crate::TermBridge::borrow_lexical_quad`]
/// without copying it. Rows stream; nothing is materialized. A read failure is
/// an error item, never an omission.
pub trait ExactScan {
    /// The row cursor; it owns its pin on the view, not the pattern borrow.
    type Rows<'view>: Iterator<Item = Result<LexicalQuad, StoreError>>
    where
        Self: 'view;

    /// Stream the quads matching `pattern`.
    fn scan(&self, pattern: QuadPattern<'_>) -> Self::Rows<'_>;

    /// Whether this view holds exactly `quad`.
    ///
    /// # Errors
    /// [`StoreError::Storage`] when the view cannot be read.
    fn contains(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool, StoreError>;
}
