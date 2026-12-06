# Conformance profile inspection

The native provider exposes one bounded registry through
`rdflib_turbo.inspect_conformance` and `rdflib_turbo.resolve_conformance`.
Both return an immutable `ConformanceInfo` snapshot. Python contains no second
parser or policy table.

```python
from rdflib_turbo import inspect_conformance, resolve_conformance

current = resolve_conformance("current")
assert current.available
assert current.kind == "current"

target = inspect_conformance(
    "rdf=1.2@2026-11-16;"
    "sparql-query=1.2@2026-12-01;"
    "shacl-core=1.2@2026-11-26"
)
assert not target.available
assert target.policy_id is None
```

This delivers the registry, native owners and Python owner operation selectors
from ADR 0085. Compiled-shape and SHACL/OWL facade operation selectors still
require their own integration. Inspection does not change execution semantics.
Only `current` resolves in this slice: it identifies existing behaviour and
does not certify exact reference or complete standards conformance.

`inspect_conformance` accepts a recognized target even when it is unavailable.
Its fields are `requested`, `canonical`, `kind`, `available`,
`unavailable_reason`, `policy_id`, `specifications` and `reference_versions`.
The latter two return independent bounded lists of selected document triples
and reference-version pairs. Editing a returned list cannot alter the profile.
The profile object itself has no public constructor or mutable attributes.

`resolve_conformance` raises `NotImplementedError` for an unavailable complete
target. Invalid syntax, duplicated/unknown fields, unregistered versions and
incompatible dependencies raise `ValueError`; non-string input raises
`TypeError`. Neither function reads data, fetches normative documents, installs
packages or substitutes a weaker profile.

Requests are capped at 1,024 UTF-8 bytes before trimming. ASCII separator
whitespace and field order do not change semantic identity. Missing standards
modules stay disabled. The initial exact-reference request is
`compat=rdflib@7.6.0,owlrl@7.6.2,pyshacl@0.40.2`; it remains unavailable because
current behaviour retains intentional differences. Future activation requires
the differential evidence and dependency-cohort checks in ADR 0085.

`policy_id` is a semantic-policy component for the current provider version and
relevant build features. It does not replace owner identity, engine-source
identity, query/namespace inputs or dataset revision in execution cache keys.
Operation propagation and cache separation still require their own integration
before the configuration API is complete.

## Immutable owner selection

`Store`, `Graph`, `Dataset` (also exported as `StoreDataset`) and the low-level
`NativeStore`/`NativeDataset` constructors accept `conformance=`. The provider
resolves it before allocating or opening storage. An unavailable request cannot
create a persistent store directory. Explicit `Dataset.from_rdflib(...,
conformance=...)` and `NativeStore.from_records(..., conformance=...)` resolve
before consuming input records.

```python
from rdflib_turbo import Dataset, Store

owner = Store(conformance="current")
dataset = Dataset(store=owner)
assert dataset.conformance.policy_id == owner.conformance.policy_id
assert dataset.copy().conformance.policy_id == owner.conformance.policy_id
```

The read-only `.conformance` property returns the native owner's inspection
snapshot. Graph views, transactions and explicit copies retain that policy,
including the original request spelling for diagnostics. Opening a view with an
explicit selection checks it against the existing owner; it cannot replace the
owner's policy. Omitting the selection on a view inherits its owner, while a new
owner defaults to `current`. Passing `None` explicitly is a type error.

A failed selection on an active transaction aborts its staged work, even if the
caller catches the selection exception. Its subsequent operations fail as closed.
Closed handles retain their immutable policy metadata for inspection.

## Operation selection

Python `Store`, `Transaction`, `Graph` and `Dataset` accept `conformance=` on
`query`, `update` and `infer`. `Dataset.infer_delta` accepts it too. Omission
inherits the owner; an explicit selection is checked by the same native
resolver before reading operation inputs, preparing a query or mutating data.
An invalid, unavailable or incompatible selection on a transaction aborts its
previous staged writes even when the caller catches the exception.

```python
graph = dataset.default_graph
graph.update('INSERT DATA { <urn:s> <urn:p> "value" }', conformance="current")
result = graph.query("ASK { ?s ?p ?o }", conformance="current")
assert result.askAnswer
assert result.conformance.policy_id == graph.conformance.policy_id
graph.infer(inference="rdfs", conformance="current")
```

All query forms retain an immutable `ConformanceInfo` snapshot on
`result.conformance`, including after the source closes. Graph query results
from `Graph`/`Dataset` create an independent native graph with the same policy.
`Store.query` keeps its existing RDFLib result-graph transport; its result
object carries the operation policy. A prepared RDFLib query is checked before
its algebra is read; this does not yet bind the external prepared object to a
policy at compilation.

Only `current` remains available. This integration does not activate a standards
profile or complete low-level native operation selectors, compiled-query/shape
identities, cache separation, or companion-package propagation. Those gates
must pass before another profile can become available.

## SHACL artifacts

The provider's `shacl.CompiledShapes` and `shacl.TargetData` constructors accept
`conformance=` and resolve it before reading their RDF input. Compiled programs
and targeting snapshots retain an immutable native request, exposed through the
read-only `conformance_request` field. Their `require_conformance` methods use
the same native registry as store construction; they do not replace the retained
policy. A compiled program checks snapshot compatibility before evaluating targets.

Compiling directly from a native graph inherits its physical owner's policy.
`SharedShapes.from_compiled` retains that policy when sharing the program with
native datasets, stores or transactions. Its `.conformance` getter returns the
same immutable inspection type used by owners. Validation and rule preparation
check the actual data owner before reading settings or staging writes; a failed
transaction check follows the existing abort path.

The companion facade uses these boundaries for its public compilation,
validation, rule and snapshot APIs. See the
[pyshacl-turbo guide](https://github.com/legra-ai/pyshacl-turbo/blob/main/docs/conformance-profiles.md).
Its dependency must select an actual published provider release containing this
API. This artifact integration does not activate additional profiles or complete
the separate prepared-query and standards-execution work.
