//! Pinned read views (ADR 0037).
use super::ExactScan;

/// A store that can pin its current committed version.
///
/// A snapshot keeps that version alive without copying quads and without
/// blocking writers; later commits are invisible to it.
pub trait PinnedSnapshots {
    /// The pinned view.
    type Snapshot: ExactScan;

    /// Pin the current committed version.
    fn pin_snapshot(&self) -> Self::Snapshot;
}
