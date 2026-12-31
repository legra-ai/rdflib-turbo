# ADR 0099: Pickle graphs in a form of our own

Status: Accepted

## Context

Programs send graphs to other processes and copy them with Python's
[`pickle`](https://docs.python.org/3/library/pickle.html) and `copy.deepcopy`. With the import
aliases of [ADR 0081](0081-rdflib-import-alias.md), these are programs that
were written for RDFLib. The statements of a graph are in the native store, which Python cannot
pickle by itself. People also keep pickles in caches and send them to other machines.

N-Quads cannot carry a graph: it has no relative names and no literals as subjects, and a reader
gives blank nodes new names. RDFLib's terms as Python objects cannot either: a `Literal` that is
unpickled gets a new spelling, so `"01"^^xsd:integer` becomes `"1"`.
They also cost more. For 1 million statements on an Apple silicon Mac:

| | `dumps` | `loads` | Size |
|---|---|---|---|
| The form below | 0.7 s | 0.9 s | 21 MB |
| A list of RDFLib's terms, added to a new graph | 3.0 s | 5.9 s | 57 MB |
| RDFLib's own graph | 4.9 s | 15.0 s | 133 MB |

## Decision

1. **The native store has a binary form** (`src/store/pickled.rs`). It holds the conformance
   profile, the names of all named graphs, also of empty ones, and the statements with their terms
   exactly as they are stored. Python's own pickling carries everything around it. So two graphs on
   one store still share one store, and an object that occurs twice is still one object. Equal
   terms that spell a language tag with other capitals, such as `"x"@en` and `"x"@EN`, are
   written apart, so each keeps its text.
2. **The form has its own number.** Every version of the package reads each form whose number it
   knows, on every platform. Any change of the form raises the number. An unknown number is an
   error that names both numbers and says to write N-Quads instead.
3. **Reading checks everything.** A hash of the content finds damage, and each term and number is
   checked too. The result is a complete store or an error.
4. **`deepcopy` is a native copy of the whole store**, without the form in between.
5. **The names in `_pickling.py` are part of the form**, with their arguments and the states of
   `Store`, `RDFLibStore` and `NamespaceBindings`. A pickle that is stored with the tests must stay
   readable.
6. **RDFLib decides what a pickle contains, and its losses are not copied.** A named graph takes
   its whole store along, a subclass of `Graph` comes back as `Graph`, and attributes that a program
   sets are lost. The base of a graph, the spelling of literals and the graph that a program chose
   as the default graph are kept. A set of prefixes that binds on first use is still to be bound
   afterwards.
7. **Two owners refuse with a `TypeError`.** Uncommitted statements belong to one transaction, and a
   store on disk belongs to its files. `graph.copy()` gives a copy in memory for both.
8. **A graph with formulas has no native store** ([ADR 0094](0094-keep-n3-formulas-in-rdflib-memory.md)).
   RDFLib's `Memory` is in the pickle in its place. RDFLib's literals read their text again when
   they are unpickled, so there `"01"^^xsd:integer` does become `"1"`.

## Consequences

- The hash finds damage, not bad intent: Python can run code from any pickle.
- The hash covers the native form only. Python checks its own part of a pickle no further than
  RDFLib's, and a changed byte there can also make Python itself reserve much memory.
- The last inference result is not in a pickle or a copy, as with `graph.copy()`.
