# turbo-store

The storage boundary of ADR 0079: static traits for what the engine, reasoner
and report code use from the store, one implementation over the vendored
Oxigraph fork, and `TermBridge` between the fork's term encoding and
[rdf-structural-model](https://crates.io/crates/rdf-structural-model) terms.

- `ExactScan`: exact quad scans by pattern and graph scope, and membership.
- `PinnedSnapshots`: pinned MVCC read views (ADR 0037).
- `JournaledStaging` / `StagedJournal` / `CommittedJournal`: pending writers
  that publish atomically and return exactly what changed (ADR 0005, 0035).
- `DescribedStore`: the outward store description, a
  [store-facade-model](https://crates.io/crates/store-facade-model)
  `StoreDescription` naming capabilities, never the implementation.

The traits are generic, never `dyn`, so callers monomorphize. Rows lease
dictionary text (ADR 0018); `TermBridge::borrow_lexical_quad` converts a row
to model terms without copying lexical text, and only nested triple terms
allocate, for their structural boxes. Lexical forms are never normalized or
evaluated (ADR 0006, 0014). RDF 1.0 string identity, `"a"^^xsd:string` apart
from `"a"`, travels as the typed `ExactExtension::ExplicitString`. Anything the
model cannot represent, such as a stored relative IRI, is a typed
`TermBridgeError`, never a dropped or rewritten term.

The `rdf-12` feature stores triple terms and directional literals. Enable it
only on this package (`cargo test -p turbo-store --features rdf-12`); the rest
of the workspace turns RDF 1.2 on in its own deliverable.

No caller uses this crate yet (slice 2); later slices move the engine,
reasoner and reports onto it.
