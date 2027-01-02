//! What a forked child may not use of its parent, and how it notices that it's a child.

#[cfg(all(unix, feature = "test-child"))]
mod child_for_tests;
mod count;
mod own;
mod shared;

#[cfg(all(unix, feature = "test-child"))]
pub use child_for_tests::in_a_child;
pub use count::{forks, watch};
pub use own::OwnOfProcess;
pub use shared::{RawSharedLock, SharedLock};
