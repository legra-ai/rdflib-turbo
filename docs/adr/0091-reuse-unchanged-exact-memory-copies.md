# ADR 0091: Reuse an exact Memory graph's native copy while its rows are unchanged

Status: Accepted; amended on 27 December 2026 with the row order of the copy.

Amends ADR 0088, whose copy no longer always ends with its call.

## Context

Since ADR 0088 an exact `rdflib.Graph` on its own `Memory` store is validated
from one native copy, built at the start of every call. The copy costs about
1.8 µs per triple, about half of it native index construction, and is repeated
in full even when nothing changed between calls. RDFLib's `Memory` store does not
dispatch removal events (`Memory.remove` never calls `Store.remove`), so change
events cannot keep a retained copy correct.

## Decision

- For an input that passes the ADR 0088 exact gate (exact `Graph`, exact
  `Memory` store, exact term classes, non-context input) and whose rows are all
  exact terms, the native copy, its Boolean flag and its blank-node map are kept
  after the call, together with strong references to the exact row tuples read
  from the graph's context set.
- A later call reuses them only if the context set holds exactly the same row
  objects: the same count, and every element identical (object identity). The
  check runs natively, without running Python code; a free-threaded build holds
  the set's critical section while it runs. Equality is never sufficient: RDFLib
  terms that compare equal can still differ in what is copied (language-tag
  case, for one).
- Otherwise, and on any uncertainty (store gone or replaced, a foreign term, a
  failed copy), the call copies as before. An eligible copy replaces the kept one;
  an ineligible one releases it.
- Graph-change events are not used.
- Copies are kept per store object and context key, the store held weakly: a
  copy is released with its store. Not keyed by `Graph`, because graphs with one
  identifier compare equal. At most four copies are kept, the least recently used
  released first. `rdflib_turbo.release_input_copy(graph)` releases one
  explicitly. There is no switch to turn reuse off.
- Each kept copy has its own lock; verifying threads share the immutable copy.
- The copy takes its rows subject by subject, in the order `Memory`'s subject
  index first saw the subjects, instead of the hash order of the row set. The
  native store gives each quad its own allocation, so this keeps the rows that
  are read together close together. If the store holds more subjects than the
  graph has rows, it is shared with other graphs: the index is not read, and
  the subjects follow the order the row set names them in.
- The row order is a hint: it never adds, drops or changes a row. It does not
  follow object addresses, although that measured slightly faster, because a
  query with `LIMIT` and no `ORDER BY` shows the row order.
- Graph subclasses, other stores, datasets and conjunctive graphs never keep a
  copy. In-place inference and other writes change the rows and are observed.

## Consequences

Repeated validation of an unchanged exact graph costs an identity check instead
of a copy. Steady-state memory grows by the kept copies (about 500 bytes per
triple) and keeps removed row tuples alive until the next call or release; the
peak is unchanged. Mutating an RDFLib term object's private attributes or its
class in place is unsupported: identity cannot see it, and it already corrupts
RDFLib's own indexes.
