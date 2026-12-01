//! Static storage traits used by the engine, reasoner and report code.
mod describe;
mod pattern;
mod scan;
mod snapshot;
mod staging;

pub use describe::DescribedStore;
pub use pattern::{GraphScope, QuadPattern};
pub use scan::ExactScan;
pub use snapshot::PinnedSnapshots;
pub use staging::{CommittedJournal, JournaledStaging, StagedJournal};
