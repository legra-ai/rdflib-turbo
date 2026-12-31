//! A channel for one value at a time, between the thread of a transaction and its caller.
//!
//! The channels of the standard library park a thread that waits. On macOS, a thread that has
//! once parked can't park again in a forked child: the system ends the child. A mutex with a
//! condition variable has no such state.
//!
//! In a forked child the other side doesn't exist, and may have held the lock when the process was
//! forked. So in another process nothing is locked, and every operation says that it has ended.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// The process that owns something which a forked child can't use.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Process(u64);

impl Process {
    pub(super) fn current() -> Self {
        // A read of memory. The number of the process is a call of the system on Linux, which a
        // short command would make several times.
        Self(turbo_forks::forks())
    }

    pub(super) fn is_current(self) -> bool {
        self == Self::current()
    }

    /// No process has this count, so a test can stand in for a forked child.
    #[cfg(test)]
    pub(super) fn another() -> Self {
        Self(u64::MAX)
    }
}

/// The other side has ended, or is in another process.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ended;

struct State<T> {
    // bounded: one value; the next sender waits until it is taken.
    value: Option<T>,
    sending: bool,
    receiving: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    /// Wakes the receiver: there is a value, or the sender has ended.
    filled: Condvar,
    /// Wakes the senders: there is room, or the receiver has ended.
    emptied: Condvar,
    process: Process,
}

impl<T> Shared<T> {
    /// The state, for its own process only. No code of a caller runs under this lock, not even
    /// the drop of a value, so it is never poisoned.
    fn state(&self) -> Result<MutexGuard<'_, State<T>>, Ended> {
        if self.process.is_current() {
            Ok(self.state.lock().unwrap_or_else(PoisonError::into_inner))
        } else {
            Err(Ended)
        }
    }
}

pub(super) struct Sender<T>(Arc<Shared<T>>);

pub(super) struct Receiver<T>(Arc<Shared<T>>);

pub(super) fn channel<T>() -> (Sender<T>, Receiver<T>) {
    channel_of(Process::current())
}

fn channel_of<T>(process: Process) -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            value: None,
            sending: true,
            receiving: true,
        }),
        filled: Condvar::new(),
        emptied: Condvar::new(),
        process,
    });
    (Sender(Arc::clone(&shared)), Receiver(shared))
}

impl<T> Sender<T> {
    /// Hand over a value, after the one before it has been taken.
    pub(super) fn send(&self, value: T) -> Result<(), Ended> {
        let mut state = self
            .0
            .emptied
            .wait_while(self.0.state()?, |state| {
                state.receiving && state.value.is_some()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if !state.receiving {
            return Err(Ended);
        }
        state.value = Some(value);
        drop(state);
        self.0.filled.notify_one();
        Ok(())
    }
}

impl<T> Receiver<T> {
    /// Wait for a value. One that was sent before the sender ended still arrives.
    pub(super) fn recv(&self) -> Result<T, Ended> {
        let mut state = self
            .0
            .filled
            .wait_while(self.0.state()?, |state| {
                state.sending && state.value.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        let value = state.value.take();
        drop(state);
        self.0.emptied.notify_one();
        value.ok_or(Ended)
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state() {
            state.sending = false;
            drop(state);
            self.0.filled.notify_one();
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state() {
            state.receiving = false;
            // It may hold the sender for an answer, which has to end too.
            let unread = state.value.take();
            drop(state);
            self.0.emptied.notify_all();
            drop(unread);
        }
    }
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
