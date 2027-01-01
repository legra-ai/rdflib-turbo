//! A lock that many threads read under, in one process and after real forks.

use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use turbo_forks::SharedLock;

#[test]
fn readers_read_together_and_a_writer_is_alone() {
    let lock = SharedLock::new(1);
    let first = lock.read();
    let second = lock.try_read().expect("a second reader");
    assert_eq!(*first + *second, 2);
    assert!(lock.try_write().is_none());
    drop((first, second));
    let mut writer = lock.try_write().expect("the readers are gone");
    assert!(lock.try_read().is_none());
    assert!(lock.try_write().is_none());
    *writer = 2;
    drop(writer);
    assert_eq!(*lock.read(), 2);
}

#[test]
fn it_needs_no_more_room_than_one_number() {
    assert_eq!(size_of::<SharedLock<[usize; 3]>>(), 32);
}

#[test]
fn threads_never_see_half_a_change_and_lose_none() {
    const THREADS: usize = 4;
    const CHANGES: u32 = 20_000;
    let lock = SharedLock::new((0_u32, 0_u32));
    let writing = AtomicU32::new(THREADS as u32);
    let start = Barrier::new(2 * THREADS);
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                for _ in 0..CHANGES {
                    let mut pair = lock.write();
                    pair.0 += 1;
                    pair.1 += 1;
                }
                writing.fetch_sub(1, Ordering::Relaxed);
            });
            scope.spawn(|| {
                start.wait();
                while writing.load(Ordering::Relaxed) != 0 {
                    let pair = lock.read();
                    assert_eq!(pair.0, pair.1);
                }
            });
        }
    });
    let expected = THREADS as u32 * CHANGES;
    assert_eq!(*lock.read(), (expected, expected));
}

#[test]
fn a_writer_that_waits_gets_its_turn_before_new_readers() {
    let lock = SharedLock::new(0);
    let reader = lock.read();
    std::thread::scope(|scope| {
        scope.spawn(|| *lock.write() = 1);
        // From the moment that it waits, nobody else may read.
        while lock.try_read().is_some() {
            std::thread::yield_now();
        }
        assert_eq!(*reader, 0, "it hasn't started");
        drop(reader);
    });
    assert_eq!(*lock.read(), 1);
}

#[cfg(unix)]
#[test]
fn a_child_takes_over_from_readers_and_from_nobody_else() {
    turbo_forks::watch().unwrap();
    let lock = SharedLock::new(1);

    // Free: the child and its child read and write.
    assert!(turbo_forks::in_a_child(|| {
        *lock.write() += 1;
        *lock.read() == 2
            && turbo_forks::in_a_child(|| {
                *lock.write() += 1;
                *lock.read() == 3
            })
            && *lock.read() == 2
    }));

    // Readers of the parent stop neither a reader nor a writer.
    let (first, second) = (lock.read(), lock.read());
    assert!(turbo_forks::in_a_child(|| {
        let value = *lock.read();
        *lock.write() += 1;
        // Nothing of those readers is left, and a child of the child finds a new one.
        let reader = lock.read();
        let right = turbo_forks::in_a_child(|| lock.try_write().is_some());
        drop(reader);
        value == 1 && right && lock.try_write().is_some_and(|value| *value == 2)
    }));

    // Threads that find it at the same time: each change counts, so only one took it over.
    for _ in 0..20 {
        assert!(turbo_forks::in_a_child(|| {
            let start = Barrier::new(8);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        start.wait();
                        for _ in 0..100 {
                            let before = *lock.read();
                            *lock.write() += 1;
                            assert!(*lock.read() > before);
                        }
                    });
                }
            });
            *lock.read() == 801 && lock.try_write().is_some()
        }));
    }
    drop((first, second));
    assert_eq!(*lock.read(), 1);

    // A writer can have changed a part. No child waits for it, and none reads that.
    let writer = lock.write();
    assert!(turbo_forks::in_a_child(|| {
        std::panic::set_hook(Box::new(|_| {}));
        let fails = |work: &dyn Fn()| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_err()
                .downcast_ref::<&str>()
                .is_some_and(|text| text.contains("Fork while no thread changes it"))
        };
        fails(&|| drop(lock.read())) && fails(&|| drop(lock.write()))
    }));
    drop(writer);

    // A writer that still waits for a reader has changed nothing.
    let reader = lock.read();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            *lock.write() = 9;
            done.store(true, Ordering::Relaxed);
        });
        while lock.try_read().is_some() {
            std::thread::yield_now();
        }
        assert!(turbo_forks::in_a_child(|| {
            let value = *lock.read();
            *lock.write() = 5;
            value == 1 && *lock.read() == 5
        }));
        assert!(!done.load(Ordering::Relaxed));
        drop(reader);
    });
    assert_eq!(*lock.read(), 9);
}
