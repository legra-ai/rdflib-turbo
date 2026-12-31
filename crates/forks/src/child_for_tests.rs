//! A forked child for tests of this and other crates.

use std::ffi::c_int;
use std::panic::{AssertUnwindSafe, catch_unwind};

unsafe extern "C" {
    fn fork() -> c_int;
    fn waitpid(process: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn _exit(status: c_int) -> !;
}

/// Whether something is true in a forked child. A child that crashes gives `false`.
#[must_use]
pub fn in_a_child(check: impl FnOnce() -> bool) -> bool {
    // SAFETY: the child runs the check and ends, without returning to the test.
    unsafe {
        let process = fork();
        if process == 0 {
            let right = catch_unwind(AssertUnwindSafe(check));
            _exit(c_int::from(right.ok() != Some(true)));
        }
        let mut status = -1;
        waitpid(process, &raw mut status, 0) == process && status == 0
    }
}
