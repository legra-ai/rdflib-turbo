# Local build dependency selection

The RocksDB build uses bindgen's default `Rustfmt` formatter. Disable bindgen's
unused `prettyplease` default feature while retaining logging and runtime
libclang loading. The generated C ABI and selected formatter are unchanged.

Bindgen 0.73.2 accepts syn 2 or 3 and prettyplease 0.2 or 0.3 independently.
Cargo can consequently select syn 2 for bindgen while prettyplease 0.3 requires
syn 3. Their incompatible AST types fail compilation even though RocksDB never
uses the optional formatter. Removing that unused feature removes the invalid
cross-crate AST boundary without downgrading the requested dependency updates
or changing the runtime binding generator.

The original `Cargo.toml.orig` remains unchanged as upstream evidence. The
normal locked persistence build is the regression gate; no build check is
skipped and no generated binding is substituted.

# A forked child

RocksDB assumes that a process never forks. A child inherits the lists of background threads and
of locked files, but neither the threads nor the locks. At its end it joined threads that
don't exist, and the C++ runtime aborted it. A database of its own waited forever for a flush, and
a directory that its parent had closed stayed refused.

`Env::Default` now registers a handler with `pthread_atfork`. In the child it replaces the thread
pools (`env/env_posix.cc`), the timer (`db/periodic_task_scheduler.cc`) and the list of locked
files (`env/fs_posix.cc`) by new, empty ones. It leaks the old ones, because another thread can
have been changing them. Nothing changes in the parent, or without a fork.

`oxrocksdb_open_or_close_begin` and `_end` in `api/` mark the time in which a thread opens or closes
a database. A fork waits until there is no such thread, because the child would wait forever for
locks that all databases share. `Env::Default` is called when the library is loaded: it calls
`pthread_atfork`, which waits for a fork that is waiting. ADR 0007 has the rules.

A thread that uses a database for the first time, or ends after it used one, takes the mutex of
`ThreadLocalPtr` (`util/thread_local.cc`) without that mark. So the handler of `Env::Default` takes the
mutex before a fork, frees it in the parent and makes a new one in the child. It is registered before
the handler of `api/`, so the system runs it after that one before a fork, and before it afterwards.

`OnThreadExit` in the same file clears the thread's pointer to the values that it frees. If the last
thread of a process isn't its main one, as in a child that another thread forked, the cleanup at the
end of the process runs in that thread too, and used the freed values again.

`oxrocksdb_process_number` in `api/` gives a number that changes in every forked child.
`vendor/oxigraph-0.5.13` uses it to refuse a database of another process.
`tests/test_forked_process.py` tests all of this.

# One file with two paths

`LockFile` refused a file that the process had locked before by comparing paths. Two mounts, or a
directory that was renamed, give one file two paths, and the system refuses a second lock
only to another process. So one process could write to a database twice, and statements
disappeared. The list of locked files in `env/fs_posix.cc` now has the device and inode number of
each file too. The look at the list, the lock and the new entry are under the mutex that was there.
Closing removes the entry. `tests/test_store_paths.py` tests this.
