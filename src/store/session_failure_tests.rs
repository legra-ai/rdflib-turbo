use std::sync::{Arc, Mutex};
use std::thread;

use oxigraph::store::Store;

use super::{Command, Connection, Control, Session, lock, reserve_writer};
use crate::store::channel::{Process, channel};
use crate::store::operations::Operation;

fn insert() -> Operation {
    Operation::Update(
        "INSERT DATA { <urn:s> <urn:p> <urn:o> }".into(),
        None,
        Default::default(),
    )
}

fn owner_failure_aborts_and_releases_writer(panic_after_write: bool) {
    let store = Store::new().unwrap();
    let control = Arc::new(Mutex::new(Control::new(store.clone())));
    let (worker_store, permit) = reserve_writer(&control).unwrap();
    // bounded: one command and one independent test-stage acknowledgement.
    let (sender, receiver) = channel();
    let (staged, observed) = channel();
    let worker = thread::spawn(move || {
        let _permit = permit;
        let mut transaction = worker_store.start_transaction().unwrap();
        let Command::Execute(operation, reply) = receiver.recv().unwrap() else {
            panic!("Expected a real native operation");
        };
        operation.execute(&mut transaction).unwrap();
        staged.send(transaction.len().unwrap()).unwrap();
        drop(reply);
        if panic_after_write {
            panic!("Native owner failed after staging its writes");
        }
        // Returning without a reply models an unexpected owner disconnection.
        // The transaction and real writer permit must still unwind normally.
    });
    let session = Session {
        connection: Mutex::new(Connection {
            sender: Some(sender),
            worker: Some(worker),
            process: Process::current(),
        }),
        process: Process::current(),
        policy: Arc::default(),
        calling: Mutex::new(None),
    };
    let error = session.execute(insert()).err().unwrap();
    assert!(
        error
            .to_string()
            .contains("Native transaction worker failed")
    );
    assert_eq!(observed.recv().unwrap(), 1);
    let connection = lock(&session.connection).unwrap();
    assert!(connection.sender.is_none());
    assert!(connection.worker.is_none());
    drop(connection);
    assert_eq!(store.len().unwrap(), 0);
    assert!(session.finish(true).is_err());
    session.finish(false).unwrap();
    let next = Session::start(control).unwrap();
    next.execute(insert()).unwrap();
    next.finish(true).unwrap();
    assert_eq!(store.len().unwrap(), 1);
}

#[test]
fn owner_disconnection_before_reply_joins_aborts_and_releases_writer() {
    owner_failure_aborts_and_releases_writer(false);
}

#[test]
fn owner_panic_before_reply_joins_aborts_and_releases_writer() {
    owner_failure_aborts_and_releases_writer(true);
}

/// What a forked child has: the same objects, but none of the threads.
fn in_another_process(session: &mut Session, control: &Mutex<Control>) {
    session.process = Process::another();
    session.connection.get_mut().unwrap().process = Process::another();
    lock(control).unwrap().writer = Some(Process::another());
}

#[test]
fn another_process_gets_an_error_and_never_waits_for_the_owner() {
    let store = Store::new().unwrap();
    let control = Arc::new(Mutex::new(Control::new(store.clone())));
    let mut session = Session::start(control.clone()).unwrap();
    session.execute(insert()).unwrap();
    in_another_process(&mut session, &control);
    // The parent may hold the lock at the moment of the fork.
    let held = lock(&session.connection).unwrap();
    for result in [
        session.execute(insert()).map(|_| ()),
        session.finish(true),
        session.prepare_changes(),
        session.accept_changes(),
        session.accept_validation(1),
        Session::start(control.clone()).map(|_| ()),
        Session::execute_inline(control.clone(), insert()).map(|_| ()),
    ] {
        let error = result.unwrap_err().to_string();
        assert!(error.contains("process that opened it"), "{error}");
    }
    session.finish(false).unwrap();
    drop(held);
    // Its own handle can go, and so can the transaction.
    lock(&control).unwrap().close().unwrap();
    assert!(lock(&control).unwrap().store.is_none());
    drop(session);
    assert_eq!(store.len().unwrap(), 0);
}

#[test]
fn a_child_that_a_function_forked_ends_the_operation() {
    let control = Arc::new(Mutex::new(Control::new(Store::new().unwrap())));
    let mut session = Session::start(control).unwrap();
    let connection = session.connection.get_mut().unwrap();
    let error = connection
        .call_serving(
            |reply| {
                drop(reply);
                Command::ReadChanges(true, channel().0)
            },
            || (),
        )
        .err()
        .unwrap();
    assert!(error.to_string().contains("worker failed"));
    connection.process = Process::another();
    let error = connection.join().unwrap_err();
    assert!(error.to_string().contains("process that opened it"));
}
