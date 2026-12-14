//! The triple-term nesting bound shared with rdf-structural-model.
use oxigraph::model::{QuadRef, TermRef};
use rdf_structural_model::{MAX_TRIPLE_TERM_DEPTH, NestingDepth};

/// A term nests triple terms deeper than [`MAX_TRIPLE_TERM_DEPTH`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("triple term nesting depth {depth} exceeds the limit of {limit}")]
pub(crate) struct NestingTooDeep {
    pub(crate) depth: usize,
    pub(crate) limit: usize,
}

impl NestingTooDeep {
    /// Enters one more triple term below `depth`, refusing the shared limit.
    pub(crate) fn descend(depth: NestingDepth) -> Result<NestingDepth, Self> {
        depth.descend().map_err(|_| Self {
            depth: depth.get() + 1,
            limit: MAX_TRIPLE_TERM_DEPTH.get(),
        })
    }
}

/// Checks one term or statement against the shared nesting bound.
///
/// Triple terms nest only in object position, so the depth of a term is the
/// length of its object chain; the walk is iterative and never recurses.
pub(crate) struct Nesting;

impl Nesting {
    /// Rejects a term whose triple-term nesting exceeds the shared limit.
    pub(crate) fn check_term(term: TermRef<'_>) -> Result<(), NestingTooDeep> {
        let mut depth = NestingDepth::ROOT;
        let mut current = term;
        while let TermRef::Triple(triple) = current {
            depth = NestingTooDeep::descend(depth)?;
            current = triple.object.as_ref();
        }
        Ok(())
    }

    /// Rejects a statement whose object nests too deeply (no other position can).
    pub(crate) fn check_quad(quad: QuadRef<'_>) -> Result<(), NestingTooDeep> {
        Self::check_term(quad.object)
    }
}
