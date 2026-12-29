# ADR 0050: Borrow native Graph views for SHACL

Status: Accepted

Graph and StoreDataset implement the same source context used by the native
Store and Transaction validation adapters. A Graph borrows only its selected
physical context through the existing engine ScopedGraph, exposing that context
as the logical default graph. It cannot read unrelated or named contexts through
SHACL patterns or SPARQL. StoreDataset retains SHACL dataset-union semantics,
independently of its default_union query option.

Carry the optional typed graph scope through the existing validation operation.
Keep derived-only rule output private until report decoding and warning policy
succeed. Map logical rule additions to the selected physical graph at acceptance;
do not build a second remapped dataset. Dataset additions use the default graph.
No Python source traversal, document serialization, base clone, independent
storage owner or new engine implementation is involved.

Graph validation reuses its existing native transaction and staged namespace
mapping. A validation takes the prefixes of the source at its start, and its report
uses only those; compiled shapes keep those of the start of their compilation. A prefix that is bound to the source meanwhile stays, and does not
stop the validation or its pending RDF and rule writes (ADR 0064). It used to abort
them, so a validation failed when another thread committed any transaction.

Committed non-inplace validation retains the pinned MVCC read implementation and
does not reserve a writer. Explicit transaction validation reads pending changes,
leaves derived output private during Python report handling, and accepts it on
the same owner. All existing rollback and report-rejection rules remain binding.

The internal protocol remains 1. The engine source and feature profile do not
change: this connects existing engine and storage capabilities at their missing
facade boundary. Extracting a separate Python distribution does not repair that
boundary and is not required by this decision.
