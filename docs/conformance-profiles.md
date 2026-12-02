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

This is the registry/inspection portion of ADR 0085. The `conformance=` keyword
has not yet been propagated to graph/store construction, inference, queries or
the SHACL/OWL facades. Inspection does not change their existing semantics.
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
Owner propagation and cache separation still require their own integration
before the configuration API is complete.
