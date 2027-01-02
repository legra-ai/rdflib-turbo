# ADR 0007: Expose a Store with scoped native transactions

Status: Accepted

ADR 0006 permits Store adoption after exact RDF identity has been established.
Expose Store as the storage API now. Dataset keeps its current inference/SHACL
implementation until both engines have direct Store/transaction adapters. Do not
route a Store through an in-memory Dataset to make those APIs appear supported.

Store() creates an in-memory Oxigraph store. Store(path) opens RocksDB. The Rust
persistence feature is optional for Rust builds; published Python wheels enable
it, while the Python constructor still defaults to memory. Unsupported builds
reject paths explicitly. Both macOS architectures require macOS 11 or later:
RocksDB uses aligned allocation unavailable to the old Intel 10.12 target. Declare
the minimum in Maturin's target tables for source builds and wheel tags, and in
Cargo's build environment for direct Rust builds. CI consumes that project policy
instead of maintaining its own target override. See
[Maturin target configuration](https://www.maturin.rs/config#target-specific-maturin-options).
close() releases the handle and rejects an active
transaction. No namespace persistence or RDFLib Store plugin contract is claimed.

Parsing and SPARQL Update use implicit transactions. An explicit Python context
exposes parse, update, query, serialize and length on its uncommitted view. Normal
exit commits; exceptions abort. A native operation failure aborts the entire
transaction, even if Python catches that failure. Reusing the closed transaction
fails. Readers on the Store see committed state, while its transaction sees its
own changes. Mutations and nested transactions on the same Store handle fail
immediately while a writer is active; they never wait for a caller-held writer.

Oxigraph's transaction borrows storage and may retain thread-affine lock guards.
Keep it on a dedicated Rust owner thread for its complete lifetime. The Python
handle owns channels for one value and a join handle, not a borrowed pointer, unsafe
lifetime extension or independently loaded extension object. Each call releases
the GIL while waiting. There is no background command queue. Terminal errors,
commit, abort and handle destruction disconnect/join the owner, ensuring rollback
and writer reservation release complete before returning. No Rust callback from
that thread invokes Python. Future inference/SHACL adapters execute there against
the same transaction.

A directory has at most one writer, whatever its path is. The system refuses a second lock on
the `LOCK` file of a database only to another process. In one process, RocksDB keeps a
list of the locked files. It compares their paths, and also their device and inode number,
because two mounts or a renamed directory give one file two real paths. The number comes
from the open file, which stays open until the database is closed, so it can't belong to another
file. One mutex covers the look at the list, the lock and the entry.
Windows itself refuses to open the file twice, by any path.

RocksDB gets the real path of the directory: absolute, without links, `.` or `..`, so it stays in
its directory when the program changes its working directory or a link. A new
directory is made first, so it has a real path too. On Windows the path is only made
absolute. Errors while opening name the path that the caller wrote.

RocksDB opens its files by path. So before every write the path must still lead to the
directory that was opened; otherwise the write is an error. The database keeps the directory open, so
its number can't belong to a new one. This costs two calls of the system per commit, and nothing
per statement. Windows doesn't move a directory with open files. The check doesn't cover what
RocksDB writes in the background, which can start after a read too. If a new directory is at the
old path by then, a file ends up there, and the database can't be opened. The README warns of this.

Another library in the same process that has a RocksDB of its own, such as `pyoxigraph`, has
its own list. On Linux and macOS neither can see the other, and the README warns of this.

A forked child has a copy of the memory, but not of the owner thread. These
rules follow:

- The channels wait with a mutex and a condition variable, never by parking a thread.
  The standard library's channels park. On macOS, a thread that has parked once can't
  park again in a forked child: the system ends the child, even if it uses a new store.
  The standard library's `RwLock` parks too, so the memory store doesn't use it.
- A child can read a graph in memory that threads of its parent were reading. A read takes three
  kinds of locks of the memory store: for the version of each statement, the counts and the last
  statement. They are a `SharedLock` of `crates/forks`: many readers or one writer.
  - Its state is one number: the count of forks of the process that took it, whether a thread
    writes, and how many read. A child takes it over in one step if only readers had it, because they
    change nothing. A writer marks the lock before its first change, so a child knows the difference.
  - If a thread was writing, the data can be half changed. The child panics with an error that says
    so. It doesn't wait, and it doesn't read that data.
  - The indexes of the store have locks of their own. A child that writes to such a graph can still
    wait for a reader of the parent there.
- A Python object is never dropped while the thread is detached from the interpreter. PyO3 would
  put it in a list for later, behind a lock that all threads share, and a child that was forked
  meanwhile waits for it forever.
- The prefixes of a graph have a guard, and a child makes its own at the first use. A change of
  the prefixes is noted before its first step, and its steps can be repeated. So a child finishes a
  change that a thread of the parent was making.
- A module that is loaded at its first use, and a plugin of RDFLib, is loaded through `_loading.py`.
  Python has a lock for each module that is being loaded, and a child would wait for it forever. A
  fork therefore waits until nobody loads. Neither a fork nor a thread waits longer than 10 seconds,
  because a plugin can itself wait for another thread.
  - `rdflib_turbo/__init__.py` imports it, so a package that builds on this one registers its own
    hooks later. A fork then takes the locks of that package first, as a thread of it does.
- RDFLib's SPARQL parser is only called through `_sparql_text.py`. A child frees that lock and the
  two of pyparsing, unless the thread that forks has them itself.
- A lock that is free in a child proves nothing about the data behind it. The threads of the
  parent go on during the fork, and macOS doesn't copy all memory at one moment. The child can get
  a free lock and half-changed data, with pointers to memory that the parent had already
  freed. Data that changes only under Python's own lock is safe, because the thread that forks
  holds that lock.
- What all graphs of the process share exists once per process: the cache of query plans and the
  kept buffers of the document readers. A child starts with empty ones. It never reads or frees
  those of its parent, and leaves their memory behind on purpose. `OwnOfProcess` in
  `crates/forks` is the only way to keep such a value. No work waits for these locks: while
  one is taken, the work goes on without it.
- A process is known by the count of forks since the library was loaded, not by its number. A
  handler of `pthread_atfork` raises the count in the child and does nothing else. Importing the
  module registers it once, and the import fails if that fails. The count is a read of memory,
  while asking for the number of the process is a system call on Linux.
  - A process that loads the library after a fork starts at zero with memory of its own, so
    nothing is missed. The same goes for a new program (`exec`, `posix_spawn`).
  - A child made without the handlers, by calling the `clone` system call directly, has the count of
    its parent and is not recognized. It must not use the library. Python makes no such child.
- Random numbers come from one generator per thread. A child has a copy of that of the thread that
  forked, and would make the same blank nodes and UUIDs as its parent and its siblings. So
  importing the module registers a function with `os.register_at_fork` that gives this generator a new
  seed in the child. Threads that start later get a seed of their own. Python runs such
  functions also for programs that fork outside Python and then call `PyOS_AfterFork_Child`, which
  Python requires of them.
  - Every name that must be new uses this generator. The keys of the standard library's
    `RandomState` repeat in a child and have no new seed, so they may only serve tables. The names of
    the blank nodes of a document also contain a number from the generator.
- The first use of a store imports no module of this package. A child that is forked while another
  thread imports a module waits for that import forever, because Python doesn't free the locks
  of modules in a child.
- Importing the module makes one empty store and reads an empty Turtle and N3 document. That
  takes the locks of a first use before any thread can hold them during a fork.
- A transaction, its channels and the writer reservation know their process. In
  another process every command and every write to that store fails with an error that
  says so. Rollback, close and handle destruction do nothing there and never wait, take
  a lock of the transaction or touch its owner. For a store in memory, reads of the
  committed state work.
- A database on disk belongs to the process that opened it. The wrapper of RocksDB keeps
  the number of that process and compares it in every function that reads, writes,
  flushes, compacts, loads files or makes a backup. In another process the function
  returns an error before RocksDB is called. This is the only place with this rule, so
  every route to the disk has it. The number is a count of forks in memory, so the
  comparison makes no system call. RocksDB keeps its own count with its own handler, so that the
  files stay safe without the rest of the library.
- Reads of a database on disk are refused as well. A background thread of the parent can hold
  a lock of RocksDB at the moment of the fork, and the parent can remove files
  that the child hasn't opened yet. This also holds for a database that was opened read-only:
  nothing removes its files, but another thread can hold the lock of the store at the moment
  of the fork. Without this rule, 4 of about 12,000 children hung on Linux while 8 threads of
  the parent queried the store. A child opens its own, which has a new lock.
- In another process, closing or dropping a database, a snapshot or a cursor leaks it.
  Nothing is joined, flushed or closed.
- A forked child forgets the background threads, the timer and the list of file locks of
  its parent. It can then open a database of its own, and end without waiting for
  threads that it doesn't have. The system keeps file locks per process, so a directory that
  the parent still has open is refused.
- Opening and closing a database takes locks that all databases of the process share, such as that of
  RocksDB's list of values per thread and that of the time zone in the system's library. A child
  that is forked meanwhile would wait for them forever. So a fork waits until no thread opens or
  closes a database, and a thread that wants to do so waits for the fork. Several threads can open
  and close at the same time. The child starts with a new gate, because threads of the parent can
  have been waiting for the old one.
  - Between begin and end, nothing calls Python, waits for its lock, forks, or registers
    a handler for forks. The thread that forks holds Python's lock, and on macOS also
    that of the system's list of handlers, so each of these would wait forever. RocksDB registers its own handler
    when the library is loaded, not when the first database is opened.
  - The first use of a database by a thread, and the end of that thread, do not go through the gate, but
    take the mutex of RocksDB's list of values per thread. So the fork takes that mutex too, after the
    gate, and the child gets a new one. RocksDB runs nothing under it that waits for another lock.
  - If a child was forked by another thread than the main one and that thread returns, the system's library
    ends the process from the end of its last thread. RocksDB has freed the values of that thread by
    then, so it also clears its pointer to them, because its cleanup at the end of the process looks there again.
  - RocksDB's background threads never end by themselves. If such a child has opened a database, they keep it
    alive on Linux after its last Python thread has returned. It must end with `os._exit`.
  - Background threads of open databases do not go through the gate. A child that opens a database
    while they write is tested, not proven.
- A store in memory that threads of the parent are using during the fork is not safe in the
  child. Its indexes have a lock for each statement, which readers take too, so the child can
  hang. On macOS it can also find an index and a count of different moments, and give a wrong
  answer. Nothing detects this. Programs fork while no other thread uses the store, or start the
  child with `spawn`.
- An explicit transaction in a child starts its owner thread there. On Linux, very few children
  ended in that start (`double free or corruption` in glibc's `pthread_create`) when threads of the
  parent parsed or used transactions during the fork. The cause inside glibc is not proven. Only
  `spawn` rules it out. Implicit transactions run on the thread of the caller.
- Two shared structures of dependencies are not ruled out as a cause of a hang or crash in such a
  child: the table of waiting threads of `parking_lot`, and PyO3's list of references to release
  later (`ReferencePool`). No test has shown either.

The transaction retains changed data in Oxigraph's native delta. Never clone the
base dataset for rollback. RDF parsing feeds quads incrementally to the transaction;
parse errors abort previously inserted quads. Python documents and query/serialized
results remain eager API boundaries. This does not promise bounded memory for an
unbounded update delta, inference closure or query result.

Dataset, Store and transaction use shared Python input/result conversion and the
same typed Rust query-result serializer. Graph query output is serialized directly
without building a second indexed Dataset. Existing Dataset graph-scope semantics
and namespace metadata are unchanged. SHACL report commit/nonconformance policy
remains an explicit decision for the engine integration slice.
