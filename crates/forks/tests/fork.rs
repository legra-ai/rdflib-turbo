//! A real fork, and first uses at the same time.
#![cfg(unix)]

use std::sync::Mutex;

use turbo_forks::{OwnOfProcess, forks, in_a_child, watch};

#[test]
fn every_process_has_its_own_value() {
    static SHARED: OwnOfProcess<Mutex<Vec<u32>>> = OwnOfProcess::new();
    let shared = || SHARED.get(Mutex::default);

    watch().unwrap();
    assert_eq!(forks(), 0);
    shared().lock().unwrap().push(1);
    assert_eq!(*shared().lock().unwrap(), [1], "the same value again");

    // The lock is free, and the child still doesn't look behind it.
    assert!(in_a_child(|| {
        let empty = forks() == 1 && shared().lock().unwrap().is_empty();
        shared().lock().unwrap().push(2);
        empty
            && *shared().lock().unwrap() == [2]
            && in_a_child(|| forks() == 2 && shared().lock().unwrap().is_empty())
    }));

    // A lock that the parent holds stops no child.
    let held = shared().lock().unwrap();
    assert!(in_a_child(|| shared().lock().unwrap().is_empty()));
    drop(held);
    assert_eq!(forks(), 0);
    assert_eq!(*shared().lock().unwrap(), [1]);
}

#[test]
fn threads_that_start_together_all_get_a_usable_value() {
    static TOGETHER: OwnOfProcess<Mutex<u32>> = OwnOfProcess::new();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| *TOGETHER.get(Mutex::default).lock().unwrap() += 1);
        }
    });
    let last = std::ptr::from_ref(TOGETHER.get(Mutex::default));
    assert!(std::ptr::eq(last, TOGETHER.get(Mutex::default)));
}
