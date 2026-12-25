//! Polling a codec on the calling thread.

use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// Run a codec future whose source and sink are in memory.
///
/// Those are always ready, so one poll completes it: no runtime, no waiting
/// and no thread switch.
///
/// # Panics
///
/// When the future waits, which would be a defect in this package.
pub(super) fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => unreachable!("a codec waited for a document in memory"),
    }
}
