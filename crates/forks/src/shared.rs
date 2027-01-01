//! A lock for data that many threads read, which a forked child can take over from readers.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use lock_api::{GuardNoSend, RawRwLock, RwLock};

use crate::forks;

/// Many readers or one writer.
///
/// A forked child has a copy of the lock, but not the threads that held it, and would wait for
/// them forever. This lock knows in which process it was taken, and whether for reading or for
/// writing. So a child goes on if only readers had it: they change nothing. If a thread was
/// writing, the data can be half changed. Nobody can end that change, and the child panics.
///
/// Hold it only for a few steps: who waits for it doesn't sleep at first. No code of a caller
/// may run under it, and nothing under it may fork.
pub type SharedLock<T> = RwLock<RawSharedLock, T>;

/// The state of a [`SharedLock`], in one number: the count of forks of the process that took it
/// last (32 bits), whether a thread writes or is about to (1 bit), and how many threads read
/// (31 bits).
///
/// It's one number so that a thread sees and changes all of it in one step. When several
/// threads of a child find the lock of a dead reader, one of them takes it over, and the others
/// see its new state.
///
/// The count goes up at each fork, also in a child of a child. The number of a process can be
/// given out again, this one can't: it would take 4,294,967,296 forks in a row, each in the
/// child of the one before.
pub struct RawSharedLock(AtomicU64);

const PROCESS: u32 = 32;
const WRITER: u64 = 1 << 31;
const READERS: u64 = WRITER - 1;

impl RawSharedLock {
    /// The state of a free lock in this process.
    #[inline]
    fn free() -> u64 {
        forks() << PROCESS
    }

    /// What `state` means in this process, whose free state is `free`.
    ///
    /// A writer first takes its bit, so that no reader comes after it, and then waits for the
    /// readers. So while there are readers, nothing has changed yet.
    #[inline]
    fn here(state: u64, free: u64) -> u64 {
        if (state ^ free) >> PROCESS == 0 {
            state
        } else if state & WRITER == 0 || state & READERS != 0 {
            free
        } else {
            changed_by_a_dead_thread()
        }
    }

    /// Take the lock if `may` allows the present state, and say so.
    #[inline]
    fn take(&self, may: impl Fn(u64) -> bool, add: u64) -> bool {
        let free = Self::free();
        let mut state = self.0.load(Ordering::Relaxed);
        loop {
            let here = Self::here(state, free);
            if !may(here) {
                return false;
            }
            match self.0.compare_exchange_weak(
                state,
                here + add,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(other) => state = other,
            }
        }
    }
}

#[cold]
#[inline(never)]
fn changed_by_a_dead_thread() -> ! {
    panic!(
        "This process was forked while another thread was changing this data in memory. The change can't be finished here. Fork while no thread changes it, or use the start method \"spawn\""
    )
}

/// Look again soon, then later: the lock is held for a few steps, unless its thread has to wait
/// for a processor.
#[cold]
fn wait(until: impl Fn() -> bool) {
    for round in 0_u32.. {
        if until() {
            return;
        }
        match round {
            0..6 => (0..1 << round).for_each(|_| std::hint::spin_loop()),
            6..40 => std::thread::yield_now(),
            _ => std::thread::sleep(Duration::from_micros(50)),
        }
    }
}

// SAFETY: a writer has its bit, which only one thread can take, and starts when there are no
// readers left. While the bit is there, no reader comes. Only locks of threads that don't exist
// in this process are taken over, and only if none of them can have changed the data.
//
// A thread can't fork while it holds the lock, as nothing under it may do so. So every release
// happens in the process that took the lock.
unsafe impl RawRwLock for RawSharedLock {
    const INIT: Self = Self(AtomicU64::new(0));

    type GuardMarker = GuardNoSend;

    #[inline]
    fn lock_shared(&self) {
        if !self.try_lock_shared() {
            wait(|| self.try_lock_shared());
        }
    }

    #[inline]
    fn try_lock_shared(&self) -> bool {
        self.take(|state| state & WRITER == 0 && state & READERS != READERS, 1)
    }

    #[inline]
    unsafe fn unlock_shared(&self) {
        let state = self.0.fetch_sub(1, Ordering::Release);
        debug_assert_eq!(state >> PROCESS, Self::free() >> PROCESS);
        debug_assert_ne!(state & READERS, 0);
    }

    #[inline]
    fn lock_exclusive(&self) {
        let mark = || self.take(|state| state & WRITER == 0, WRITER);
        if !mark() {
            wait(mark);
        }
        let alone = || self.0.load(Ordering::Acquire) & READERS == 0;
        if !alone() {
            wait(alone);
        }
    }

    #[inline]
    fn try_lock_exclusive(&self) -> bool {
        self.take(|state| state & (WRITER | READERS) == 0, WRITER)
    }

    #[inline]
    unsafe fn unlock_exclusive(&self) {
        let state = self.0.fetch_and(!WRITER, Ordering::Release);
        debug_assert_eq!(state, Self::free() | WRITER);
    }
}
