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

RDFLib's manager binds its initial set as one step, in which other threads wait. It
waits for a reservation to end, because a read must not fail. The committing thread
itself never waits: a finalizer that reads the prefixes of a new graph in the middle
of its commit gets the error.

## Prefixes that others bind meanwhile

A transaction works on a copy of the prefixes. If the revision has not changed at
its commit, its maps replace those of the owner. Otherwise another thread has bound
a prefix since, perhaps only by a first read. That used to fail the transaction.

Now the maps are merged, under the guard, in the step that reserves them. So there
are no other attempts. The bindings of the owner stay, and those that the
transaction made come after them by the rules of RDFLib's own manager, as in two
binds after each other: a taken prefix gets a number, `replace` replaces, and a new
prefix takes the place of another one for the same namespace. A merge that fails
does so before the native commit, and changes nothing.

For this, the mapping remembers which prefixes were bound to it and how, at most
one entry for each binding. A parse and a public inference delta use the same step.

For transaction facades, metadata preparation and reservation occur inside the
native context before its exit commits RDF. Public infer_delta finishes its
requested result and metadata preparation before accepting pending inference.
Tests inject failures in either map, observe competing binds at the actual native
commit boundary, preserve graph domains and namespace-owner identity, and retain
independence from escaped transaction metadata.
