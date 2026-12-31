//! A value that each process makes for itself.

use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use crate::forks;

/// No process has this count of forks.
const NOBODY: u64 = u64::MAX;

/// A shared value of the process, which a forked child never takes over.
///
/// While one thread forks, the others go on, and the system doesn't copy all memory at the same
/// moment. So a child can find a lock free and behind it a value that's half old and half new,
/// with pointers to memory that the parent had already freed. A free lock proves nothing there.
///
/// That's why a child doesn't look at the value of its parent, not even to free it: it leaves
/// the memory behind and makes its own value. Every child leaves at most a copy that it shares
/// with its parent until one of them writes to it.
pub struct OwnOfProcess<T: 'static> {
    /// The count of forks of the process that made the value. Written after `value`.
    maker: AtomicU64,
    value: AtomicPtr<T>,
}

impl<T: Sync> OwnOfProcess<T> {
    /// Nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            maker: AtomicU64::new(NOBODY),
            value: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    /// The value of this process, made at the first use.
    ///
    /// Threads with a first use at the same time can each get a value of their own. The last
    /// one stays; the others are left behind, because their threads may still use them.
    pub fn get(&self, make: impl FnOnce() -> T) -> &'static T {
        let process = forks();
        if self.maker.load(Ordering::Acquire) == process {
            // SAFETY: a thread of this process has written the pointer before its count, and
            // the value is never freed.
            return unsafe { &*self.value.load(Ordering::Acquire) };
        }
        let made: &'static T = Box::leak(Box::new(make()));
        self.value
            .store(std::ptr::from_ref(made).cast_mut(), Ordering::Release);
        self.maker.store(process, Ordering::Release);
        made
    }
}

impl<T: Sync> Default for OwnOfProcess<T> {
    fn default() -> Self {
        Self::new()
    }
}
