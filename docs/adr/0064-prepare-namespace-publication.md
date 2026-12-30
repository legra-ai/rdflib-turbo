# ADR 0064: Prepare and reserve namespace publication before RDF commit

Status: Accepted for source wiring; coordinated installed-wheel acceptance pending.

Graph transactions, Dataset transactions and public inference deltas previously
committed native RDF before copying namespace maps into the caller. A copy failure
therefore raised after RDF had already changed. A competing bind during detached
native acceptance could also be overwritten by the later namespace replacement.

Prepare both independent namespace maps and the next revision before committing
RDF. Reserve the caller's existing NamespaceBindings object. The reservation lasts through native acceptance and
publication. Publish only preallocated references and revision;
release the reservation on native failure. Never restore a copied RDF base or
share mutable maps with an escaped transaction facade.

Bind normalizes caller arguments before acquiring the guard of the mapping, then
changes maps and revision under it. Two-map snapshots and iteration use the same
guard, so iteration gives the bindings of one moment. Lookups of one name acquire
no lock.

## Waiting and failing

At first every use of a guard that was taken raised an error. But the first read of
a graph's prefixes binds RDFLib's initial set, so threads that only read or queried
a new graph failed. Two threads that bound a prefix failed too. RDFLib does not raise
there. So there are two cases:

1. **A short change, copy or iteration: wait.** The guard is held for a few map
   operations. They call no code of a user and wait for no other thread, and Python
   releases the GIL while a thread waits. So this cannot deadlock.
2. **A reservation: a bind raises at once.** It lasts as long as the native commit,
   which has already taken the bindings that it publishes. The guard is free
   meanwhile, so reads and copies give the published maps.

The first read binds the initial set in one step, and waits for a reservation to end,
because a read must not fail. The committing thread itself never waits: a finalizer
that is the first to read the prefixes in the middle of its commit gets the error.

A signal handler or finalizer can also bind in the middle of a change of its own
thread, which the guard lets in. The change would then overwrite that bind. So each
change first asks whether this thread has the guard, and raises the error if it does.
The guard itself is the only mark of a change, and `with` releases it, so an interrupt
leaves nothing behind that other threads wait for. The caller of a commit releases its
reservation, whatever happened, and only its own.

CPython 3.14 has a gap there: a signal can raise after `with` has taken a lock and
before it is sure to give it back. Then every other thread would wait forever. The
outermost method knows that its thread did not have the guard before, so after an
exception it gives back a guard that is still held.

## Prefixes that others bind meanwhile

A transaction works on a copy of the prefixes. If the revision has not changed at
its commit, its maps replace those of the owner. Otherwise another thread has bound
a prefix since, perhaps only by a first read. That used to fail the transaction,
also in a program with one thread.

Now the maps are merged, under the guard, in the step that reserves them. So there
are no other attempts. The bindings of the owner stay, and the calls of the
transaction come after them through RDFLib's own manager: a taken prefix gets a
number, `replace` replaces, and a new prefix takes the place of another one for the
same namespace. So the result is always that of the calls after each other. A merge
that fails does so before the native commit, and changes nothing.

For this, the private bindings of a transaction note each call with its arguments, in
order. The end result is not enough: it does not tell that a prefix with a number was
asked for without one, or that a call replaced a prefix that was still free. Equal
calls share one record, but each keeps its place, because an equal call can have
another effect after the calls in between. A bind that goes to the store directly has
no such call; it counts as one that replaces if its prefix was taken.

A parse for the first use of a graph also binds the initial set. That is one entry,
which is left out if the graph was used for the first time meanwhile: RDFLib would not
bind it again. A parse and a public inference delta use the same step.

## Prefixes that a reader makes up

`serialize` and `qname` make up a prefix such as `ns1` for a namespace that has none.
RDFLib looks for a prefix first and then binds `ns1` in place of any other. Another
thread can publish a parse in between, so the prefix of the document was lost.

The search and the bind are one step here, under the guard. A made-up prefix never
replaces another one, and two threads never make up the same one. This also holds for
the second split of an IRI, which RDF/XML needs if the local name is no XML name. A
transaction notes such a prefix as one that replaces nothing, so at its commit a prefix
that others gave meanwhile stays.

The statements of a commit are visible just before its prefixes. A thread that then finds
no prefix waits for the end of the commit, as a first read does, and uses the prefix of
the document. So this holds for every format, also for RDF/XML, whose prefixes do not
replace one that a namespace has. The thread that commits cannot wait for itself, and gets
the error. So does a process that was forked during a commit, here and at a first read: it
has a copy of the reservation, but not the thread that ends it. Nothing waits for the
reading of a document.

The other direction is as in RDFLib: `bind` and a Turtle document replace a made-up
prefix, and RDF/XML, `bind(override=False)` and the `PREFIX` of an update keep it.

These limits stay:

- A store of a caller with its own `bind`, `prefix` or `namespace` decides about its
  prefixes itself, and need not have them in our maps. It gets the calls of RDFLib in
  RDFLib's order, after the end of a commit that runs. So a made-up prefix can still
  replace one that another thread gives in between, as in RDFLib.
- RDFLib's own `NamespaceManager` works as in RDFLib: the one that a caller makes, and that
  of a formula (`QuotedGraph`), which TriG output also uses. N3 output uses that of the
  document.
- A text is not written from one moment of the prefixes. If a prefix changes meanwhile, the
  text can use one that it does not declare.
- `namespaces()` during a commit can lack the prefixes of statements that are visible.
- A graph with formulas takes the statements of a document before its prefixes, without a
  reservation. A prefix that is made up in between can stay after an RDF/XML parse.

For transaction facades, metadata preparation and reservation occur inside the
native context before its exit commits RDF. Public infer_delta finishes its
requested result and metadata preparation before accepting pending inference.
Tests inject failures in either map, observe competing binds at the actual native
commit boundary, preserve graph domains and namespace-owner identity, and retain
independence from escaped transaction metadata.
