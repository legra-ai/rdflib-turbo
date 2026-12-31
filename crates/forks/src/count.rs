//! The count of forks between the process that loaded the library and this one.

use std::sync::atomic::{AtomicU64, Ordering};

static FORKS: AtomicU64 = AtomicU64::new(0);

/// How many forks lie between the process that loaded the library and this one.
///
/// A read of memory: asking the system for the number of the process is a call on Linux.
/// Without [`watch`], or in a child that was made without the handlers of `fork`, it doesn't
/// change.
#[inline]
pub fn forks() -> u64 {
    FORKS.load(Ordering::Relaxed)
}

/// Count from now on. For the start of the library, once.
///
/// # Errors
///
/// The system has no memory for the handler.
#[cfg(unix)]
pub fn watch() -> std::io::Result<()> {
    use std::ffi::c_int;

    type Handler = Option<unsafe extern "C" fn()>;

    unsafe extern "C" {
        fn pthread_atfork(before: Handler, parent: Handler, child: Handler) -> c_int;
    }

    /// Runs in the child, before anything else of it. Only this is safe there.
    unsafe extern "C" fn forked() {
        FORKS.fetch_add(1, Ordering::Relaxed);
    }

    // SAFETY: the handler has the type that the system expects, and changes one atomic number.
    match unsafe { pthread_atfork(None, None, Some(forked)) } {
        0 => Ok(()),
        failed => Err(std::io::Error::from_raw_os_error(failed)),
    }
}

/// No process can fork here.
///
/// # Errors
///
/// None.
#[cfg(not(unix))]
pub fn watch() -> std::io::Result<()> {
    Ok(())
}
