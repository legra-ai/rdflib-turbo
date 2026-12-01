//! The adapter implementation over the vendored Oxigraph fork.
mod description;
mod journal;
mod rows;
mod snapshot;
mod store;

pub use journal::{ForkChanges, ForkJournal};
pub use rows::LexicalRows;
pub use snapshot::ForkSnapshot;
pub use store::ForkStore;
