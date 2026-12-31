//! A transaction stays on its native owner thread; no borrowed handle escapes.
#[cfg(all(test, feature = "allocation-profiling"))]
use crate::allocation_tests::trace;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, ThreadId};

use oxigraph::store::{Store, Transaction};
use pyshacl_turbo_engine::Options;

use crate::{Error, Result};

use super::channel::{Ended, Process, Receiver, Sender, channel};
use super::functions::{Request, Route, Stopped};
use super::operations::{Operation, Reply};

pub(super) struct Control {
    pub store: Option<Store>,
    /// The process whose transaction writes to this store.
    writer: Option<Process>,
    pub policy: Arc<crate::conformance::Policy>,
}

impl Control {
    #[cfg(test)]
    pub fn new(store: Store) -> Self {
        Self::with_policy(store, Arc::default())
    }

    pub fn with_policy(store: Store, policy: Arc<crate::conformance::Policy>) -> Self {
        Self {
            store: Some(store),
            writer: None,
            policy,
        }
    }

    pub fn read(&self) -> Result<Store> {
        self.store.clone().ok_or_else(closed)
    }

    /// A forked child can close its handle: the transaction there belongs to its parent.
    pub fn close(&mut self) -> Result<()> {
        if self.writer.is_some_and(Process::is_current) {
            return Err(active());
        }
        self.store.take();
        Ok(())
    }

    /// Close the store while the caller's own writer holds it, so that no other
    /// writer gets in between: a statement it added would be lost.
    pub fn retire(&mut self) -> Result<()> {
        if self.writer.is_none() {
            return Err(Error::Runtime("Retiring a store needs its writer".into()));
        }
        self.store.take();
        Ok(())
    }
}

fn closed() -> Error {
    Error::Runtime("Store or transaction is closed".into())
}

fn active() -> Error {
    Error::Runtime("Store has an active transaction".into())
}

/// A forked child has no copy of the thread that owns the transaction.
fn elsewhere() -> Error {
    Error::Runtime(
        "This process was forked while the store had an active transaction, which only the \
         process that opened it can use"
            .into(),
    )
}

fn failed() -> Error {
    Error::Runtime("Native transaction worker failed".into())
}

pub(super) fn lock<T>(value: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    value
        .lock()
        .map_err(|_| Error::Runtime("Store lock poisoned".into()))
}

struct WriterPermit(Arc<Mutex<Control>>);

impl Drop for WriterPermit {
    fn drop(&mut self) {
        // Poison remains visible to callers; never recover a possibly invalid store.
        if let Ok(mut control) = self.0.lock() {
            control.writer = None;
        }
    }
}

enum Command {
    Execute(Box<Operation>, Sender<Result<Reply>>),
    Finish(bool, Sender<Result<Reply>>),
    FinishChanges(Sender<Result<Reply>>),
    PrepareChanges(Sender<Result<Reply>>),
    ReadChanges(bool, Sender<Result<Reply>>),
    AcceptChanges(Sender<Result<Reply>>),
    DiscardRemovals(Sender<Result<Reply>>),
    AcceptValidation(u64, Sender<Result<Reply>>),
}

struct Connection {
    sender: Option<Sender<Command>>,
    worker: Option<JoinHandle<()>>,
    process: Process,
}

impl Connection {
    /// End the worker and wait for it. In a forked child there is none.
    fn join(&mut self) -> Result<()> {
        self.sender.take();
        let worker = self.worker.take();
        if !self.process.is_current() {
            // Even letting go of the handle would touch a thread that isn't there.
            std::mem::forget(worker);
            return Err(elsewhere());
        }
        if let Some(worker) = worker {
            worker.join().map_err(|_| failed())?;
        }
        Ok(())
    }

    fn call(&mut self, command: impl FnOnce(Sender<Result<Reply>>) -> Command) -> Result<Reply> {
        self.call_serving(command, || ())
    }

    fn call_serving(
        &mut self,
        command: impl FnOnce(Sender<Result<Reply>>) -> Command,
        serve: impl FnOnce(),
    ) -> Result<Reply> {
        let sender = self.sender.as_ref().ok_or_else(closed)?;
        // bounded: one synchronous request and one response per caller, no queued jobs.
        let (reply, receiver) = channel();
        let result = sender
            .send(command(reply))
            .map_err(|Ended| failed())
            .and_then(|()| {
                serve();
                receiver.recv().map_err(|Ended| failed())?
            });
        if result.is_err() {
            self.join()?;
        }
        result
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Disconnect aborts on the worker, then joins before releasing the handle.
        let _ = self.join();
    }
}

pub(super) struct Session {
    connection: Mutex<Connection>,
    process: Process,
    policy: Arc<crate::conformance::Policy>,
    /// The thread that runs a registered function for the current operation.
    calling: Mutex<Option<ThreadId>>,
}

fn reserve_writer(control: &Arc<Mutex<Control>>) -> Result<(Store, WriterPermit)> {
    let store = {
        let mut state = lock(control)?;
        let store = state.read()?;
        if let Some(writer) = state.writer {
            return Err(if writer.is_current() {
                active()
            } else {
                elsewhere()
            });
        }
        state.writer = Some(Process::current());
        store
    };
    Ok((store, WriterPermit(control.clone())))
}

impl Session {
    pub(super) fn policy(&self) -> Arc<crate::conformance::Policy> {
        self.policy.clone()
    }

    /// The connection, unless a function that this transaction calls asks for it: the
    /// transaction waits for that function, so both would wait forever.
    fn connection(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        // Another thread may have held these locks when the process was forked.
        if !self.process.is_current() {
            return Err(elsewhere());
        }
        if *lock(&self.calling)? == Some(thread::current().id()) {
            return Err(Error::Runtime(
                "A registered function cannot use the transaction that calls it".into(),
            ));
        }
        lock(&self.connection)
    }

    pub fn prepare_changes(&self) -> Result<()> {
        self.connection()?.call(Command::PrepareChanges).map(|_| ())
    }

    pub fn read_changes(&self, added: bool) -> Result<(Vec<oxigraph::store::LexicalQuad>, bool)> {
        match self
            .connection()?
            .call(|reply| Command::ReadChanges(added, reply))?
        {
            Reply::ChangeBatch(batch) => Ok(*batch),
            _ => unreachable!("prepared changed batch reply"),
        }
    }

    pub fn discard_removals(&self) -> Result<()> {
        self.connection()?
            .call(Command::DiscardRemovals)
            .map(|_| ())
    }

    pub fn accept_changes(&self) -> Result<()> {
        let mut connection = self.connection()?;
        let result = connection.call(Command::AcceptChanges);
        connection.join()?;
        result.map(|_| ())
    }

    pub fn finish_changes(&self) -> Result<oxigraph::store::CommittedChanges> {
        let mut connection = self.connection()?;
        let result = connection.call(Command::FinishChanges);
        connection.join()?;
        match result? {
            Reply::CommittedChanges(changes) => Ok(*changes),
            _ => unreachable!("native committed changes reply type"),
        }
    }

    pub fn execute_inline(control: Arc<Mutex<Control>>, operation: Operation) -> Result<Reply> {
        // An implicit transaction never outlives this native call. Borrow it on
        // the caller thread; only explicit multi-call sessions require an owner.
        let (store, _permit) = reserve_writer(&control)?;
        let mut transaction = store
            .start_transaction()
            .map_err(|e| Error::Runtime(e.to_string()))?;
        let reply = match operation.execute(&mut transaction)? {
            Reply::StagedValidation(staged) => {
                let (report, additions) = *staged;
                additions.apply(&mut transaction);
                Reply::Validation(Box::new(report))
            }
            reply => reply,
        };
        transaction
            .commit()
            .map_err(|e| Error::Runtime(e.to_string()))?;
        Ok(reply)
    }

    pub fn start(control: Arc<Mutex<Control>>) -> Result<Self> {
        let policy = lock(&control)?.policy.clone();
        let (store, permit) = reserve_writer(&control)?;
        // bounded: channels retain at most the current command/response.
        let (sender, receiver) = channel();
        let (ready, started) = channel();
        let worker = thread::Builder::new()
            .name("rdf-transaction".into())
            .spawn(move || {
                let _permit = permit;
                let transaction = store
                    .start_transaction()
                    .map_err(|e| Error::Runtime(e.to_string()));
                match transaction {
                    Ok(transaction) => {
                        #[cfg(all(test, feature = "allocation-profiling"))]
                        trace::mark("worker_transaction_ready", 0, (0, 0));
                        if ready.send(Ok(())).is_ok() {
                            run(transaction, receiver);
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })
            .map_err(|e| Error::Runtime(e.to_string()))?;
        let process = Process::current();
        let session = Self {
            connection: Mutex::new(Connection {
                sender: Some(sender),
                worker: Some(worker),
                process,
            }),
            process,
            policy,
            calling: Mutex::new(None),
        };
        started.recv().map_err(|Ended| failed())??;
        Ok(session)
    }

    pub fn execute(&self, operation: Operation) -> Result<Reply> {
        self.connection()?
            .call(|reply| Command::Execute(Box::new(operation), reply))
    }

    /// Execute an operation that calls registered functions, which run on this thread.
    pub fn execute_with_calls(
        &self,
        operation: Operation,
        requests: Receiver<Request>,
        serve: impl Fn(Request),
    ) -> Result<Reply> {
        let mut connection = self.connection()?;
        *lock(&self.calling)? = Some(thread::current().id());
        let result = connection.call_serving(
            |reply| Command::Execute(Box::new(operation), reply),
            // The senders are part of the operation, so this ends with it.
            move || {
                while let Ok(request) = requests.recv() {
                    serve(request);
                }
            },
        );
        *lock(&self.calling)? = None;
        result
    }

    /// Execute an operation on shapes. The functions that their SPARQL calls run on this thread.
    pub fn execute_shapes(
        &self,
        mut options: Options,
        operation: impl FnOnce(Options) -> Operation,
    ) -> Result<Reply> {
        let Some(registered) = options.registered.take() else {
            return self.execute(operation(options));
        };
        // bounded: the evaluation waits for each answer.
        let (sender, requests) = channel();
        options.registered = Some(registered.through(Arc::new(Route::Caller(Arc::new(sender)))));
        self.execute_with_calls(operation(options), requests, |request| {
            request.answer_with(|name, arguments| {
                registered.call(name, arguments).map_err(|_| Stopped)
            });
        })
    }

    pub fn accept_validation(&self, revision: u64) -> Result<()> {
        self.connection()?
            .call(|reply| Command::AcceptValidation(revision, reply))
            .map(|_| ())
    }

    /// Commit or roll back. A forked child has nothing to roll back.
    pub fn finish(&self, commit: bool) -> Result<()> {
        if !commit && !self.process.is_current() {
            return Ok(());
        }
        let mut connection = self.connection()?;
        if connection.sender.is_none() && !commit {
            return Ok(());
        }
        let result = connection.call(|reply| Command::Finish(commit, reply));
        connection.join()?;
        result.map(|_| ())
    }
}

fn run(mut transaction: Transaction<'_>, receiver: Receiver<Command>) {
    let mut revision = 0_u64;
    let mut pending: Option<(u64, super::shacl::ValidationDelta)> = None;
    let mut changes: Option<super::prepared_changes::StagedRows> = None;
    while let Ok(command) = receiver.recv() {
        match command {
            Command::Execute(operation, reply) => {
                let operation = *operation;
                let result = (|| {
                    if changes.is_some() {
                        return Err(Error::Runtime(
                            "Transaction has prepared inference changes".into(),
                        ));
                    }
                    if pending.is_some()
                        && matches!(
                            operation,
                            Operation::Validate { .. }
                                | Operation::ValidateInferred { .. }
                                | Operation::ExpandRules { .. }
                        )
                    {
                        return Err(Error::Runtime(
                            "Transaction already has pending validation".into(),
                        ));
                    }
                    if operation.mutates() {
                        revision = next_revision(revision)?;
                    }
                    match operation.execute(&mut transaction)? {
                        Reply::StagedRules(staged) => {
                            let (output, additions) = *staged;
                            pending = Some((revision, additions));
                            Ok(Reply::PreparedRules(Box::new((output, revision))))
                        }
                        Reply::StagedValidation(staged) => {
                            let (report, additions) = *staged;
                            pending = Some((revision, additions));
                            Ok(Reply::PreparedValidation(Box::new((report, revision))))
                        }
                        reply => Ok(reply),
                    }
                })();
                let abort = result.is_err();
                if reply.send(result).is_err() || abort {
                    return;
                }
            }
            Command::PrepareChanges(reply) => {
                let result = if changes.is_some() || pending.is_some() {
                    Err(Error::Runtime(
                        "Transaction already has prepared output".into(),
                    ))
                } else {
                    super::prepared_changes::StagedRows::prepare(&mut transaction).map(|prepared| {
                        changes = Some(prepared);
                        Reply::Done
                    })
                };
                let abort = result.is_err();
                if reply.send(result).is_err() || abort {
                    return;
                }
            }
            Command::ReadChanges(added, reply) => {
                let result = changes
                    .as_mut()
                    .ok_or_else(|| Error::Runtime("Transaction has no prepared changes".into()))
                    .and_then(|changes| changes.batch(&transaction, added))
                    .map(|batch| Reply::ChangeBatch(Box::new(batch)));
                let abort = result.is_err();
                if reply.send(result).is_err() || abort {
                    return;
                }
            }
            Command::DiscardRemovals(reply) => {
                let result = changes
                    .as_mut()
                    .ok_or_else(|| Error::Runtime("Transaction has no prepared changes".into()))
                    .map(|changes| {
                        changes.discard_removals();
                        Reply::Done
                    });
                let abort = result.is_err();
                if reply.send(result).is_err() || abort {
                    return;
                }
            }
            Command::AcceptChanges(reply) => {
                let result = changes
                    .take()
                    .ok_or_else(|| Error::Runtime("Transaction has no prepared changes".into()))
                    .and_then(|changes| changes.accept(transaction))
                    .map(|()| Reply::Done);
                let _ = reply.send(result);
                return;
            }
            Command::AcceptValidation(expected, reply) => {
                let result = (|| {
                    let (prepared_revision, additions) = pending.take().ok_or_else(|| {
                        Error::Runtime("Transaction has no pending validation".into())
                    })?;
                    if expected != prepared_revision || revision != expected {
                        return Err(Error::Runtime(
                            "Transaction changed while processing validation output".into(),
                        ));
                    }
                    revision = next_revision(revision)?;
                    additions.apply(&mut transaction);
                    Ok(Reply::Done)
                })();
                let abort = result.is_err();
                if reply.send(result).is_err() || abort {
                    return;
                }
            }
            Command::Finish(commit, reply) => {
                let result = if commit && (pending.is_some() || changes.is_some()) {
                    Err(Error::Runtime(
                        "Cannot commit before validation output is accepted".into(),
                    ))
                } else if commit {
                    #[cfg(all(test, feature = "allocation-profiling"))]
                    trace::mark("worker_commit_before", 0, (0, 0));
                    let result = transaction
                        .commit()
                        .map_err(|e| Error::Runtime(e.to_string()));
                    #[cfg(all(test, feature = "allocation-profiling"))]
                    trace::mark("worker_commit_after", 0, (0, 0));
                    result
                } else {
                    drop(changes.take());
                    drop(transaction);
                    Ok(())
                };
                let _ = reply.send(result.map(|()| Reply::Done));
                return;
            }
            Command::FinishChanges(reply) => {
                let result = if pending.is_some() || changes.is_some() {
                    Err(Error::Runtime(
                        "Cannot capture changes with pending validation".into(),
                    ))
                } else {
                    transaction
                        .commit_with_changes()
                        .map(|changes| Reply::CommittedChanges(Box::new(changes)))
                        .map_err(|error| Error::Runtime(error.to_string()))
                };
                let _ = reply.send(result);
                return;
            }
        }
    }
}

fn next_revision(revision: u64) -> Result<u64> {
    revision
        .checked_add(1)
        .ok_or_else(|| Error::Runtime("Transaction revision exhausted".into()))
}

#[cfg(test)]
#[path = "session_failure_tests.rs"]
mod failure_tests;
