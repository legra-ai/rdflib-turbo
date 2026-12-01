//! The lexical row cursor shared by every fork view.
use oxigraph::store::{GeneralizedLexicalQuadRows, GeneralizedQuadIter, LexicalQuad};

use crate::StoreError;

/// Streams leased lexical rows from a fork cursor that owns its pinned view.
#[must_use]
pub struct LexicalRows<'view>(GeneralizedLexicalQuadRows<'view>);

impl<'view> LexicalRows<'view> {
    pub(super) fn new(cursor: GeneralizedQuadIter<'view>) -> Self {
        Self(cursor.project_quad_lexical())
    }
}

impl Iterator for LexicalRows<'_> {
    type Item = Result<LexicalQuad, StoreError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|row| row.map_err(StoreError::from))
    }
}
