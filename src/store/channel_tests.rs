use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use super::{Ended, Process, Receiver, Sender, channel, channel_of};

/// Long enough for the other thread to wait in nearly every run. No result depends on it.
const PAUSE: Duration = Duration::from_millis(20);

#[test]
fn values_arrive_once_and_in_order() {
    let (sender, receiver) = channel();
    let producer = thread::spawn(move || (0..20_000).try_for_each(|value| sender.send(value)));
    for expected in 0..20_000 {
        assert_eq!(receiver.recv(), Ok(expected));
    }
    assert_eq!(receiver.recv(), Err(Ended));
    producer.join().unwrap().unwrap();
}

#[test]
fn no_wake_up_is_lost_between_requests_and_answers() {
    let (ask, asked) = channel::<(u32, Sender<u32>)>();
    let worker = thread::spawn(move || {
        while let Ok((value, answer)) = asked.recv() {
            answer.send(value + 1).unwrap();
        }
    });
    for value in 0..20_000 {
        let (answer, answered) = channel();
        ask.send((value, answer)).unwrap();
        assert_eq!(answered.recv(), Ok(value + 1));
    }
    drop(ask);
    worker.join().unwrap();
}

#[test]
fn several_senders_wait_for_room() {
    let (sender, receiver) = channel();
    let (sender, start) = (Arc::new(sender), Arc::new(Barrier::new(4)));
    let senders: Vec<_> = (0..4_u64)
        .map(|number| {
            let (sender, start) = (Arc::clone(&sender), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                (0..1_000).try_for_each(|_| sender.send(number))
            })
        })
        .collect();
    drop(sender);
    let mut total = 0;
    while let Ok(number) = receiver.recv() {
        total += number;
    }
    assert_eq!(total, 6_000);
    for sender in senders {
        sender.join().unwrap().unwrap();
    }
}

#[test]
fn a_waiting_receiver_wakes_when_the_sender_ends_or_panics() {
    for panics in [false, true] {
        let (sender, receiver) = channel::<()>();
        let worker = thread::spawn(move || {
            let _sender = sender;
            thread::sleep(PAUSE);
            assert!(!panics, "The worker failed");
        });
        assert_eq!(receiver.recv(), Err(Ended));
        assert_eq!(worker.join().is_err(), panics);
    }
}

#[test]
fn a_waiting_sender_wakes_when_the_receiver_ends() {
    let (sender, receiver) = channel();
    sender.send(1).unwrap();
    let waiting = thread::spawn(move || sender.send(2));
    thread::sleep(PAUSE);
    drop(receiver);
    assert_eq!(waiting.join().unwrap(), Err(Ended));
}

#[test]
fn an_unread_value_ends_with_the_receiver() {
    // A command that nobody reads holds the sender of its answer.
    let (commands, receiver) = channel::<Sender<()>>();
    let (answer, answered) = channel();
    commands.send(answer).unwrap();
    drop(receiver);
    assert_eq!(answered.recv(), Err(Ended));
    assert_eq!(commands.send(channel().0), Err(Ended));
}

#[test]
fn another_process_touches_nothing() {
    struct Counted(Arc<AtomicUsize>);
    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let dropped = Arc::new(AtomicUsize::new(0));
    let (sender, receiver): (Sender<Counted>, Receiver<Counted>) = channel_of(Process::another());
    // A thread of the parent held the lock at the fork.
    let shared = Arc::clone(&sender.0);
    let held = shared.state.lock().unwrap();
    assert!(sender.send(Counted(dropped.clone())).is_err());
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
    assert!(receiver.recv().is_err());
    drop(sender);
    drop(receiver);
    assert!(held.sending && held.receiving);
}
