#![doc = include_str!("../README.md")]

mod adapter;
mod bridge;
mod error;
mod fork;

pub use adapter::{
    CommittedJournal, DescribedStore, ExactScan, GraphScope, JournaledStaging, PinnedSnapshots,
    QuadPattern, StagedJournal,
};
pub use bridge::{
    BlankNodeScope, BorrowedGraphName, BorrowedQuad, BorrowedTerm, BorrowedTriple, ExactExtension,
    ExactPayload, IntoOwnedModel, OwnedGraphName, OwnedQuad, OwnedTerm, OwnedTriple, TermBridge,
};
pub use error::{StoreError, TermBridgeError};
pub use fork::{ForkChanges, ForkJournal, ForkSnapshot, ForkStore, LexicalRows};
