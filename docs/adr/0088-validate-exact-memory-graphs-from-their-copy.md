# ADR 0088: Validate exact Memory graphs from their copy

Status: Accepted; amended by ADR 0091, which keeps an unchanged graph's copy
between calls.

## Context

Ordinary RDFLib input (`BooleanInput`) is copied into one native dataset per
validation call. Programs with `sh:targetClass` or implicit class targets
nevertheless acquired their focus nodes, and then every focus node's values,
through the live source (`Graph.subjects`, `transitive_subjects`, `objects`).
That authority exists for sources whose reads can run user code: Graph
subclasses with overridden accessors, other stores, term subclasses, and
occurrence-specific Boolean words. For the published DCAT-AP 3.0.0 shapes the
callbacks were 91% of a call on a real `rdflib.Graph`.

For an exact `rdflib.Graph` on its own default `Memory` store holding only exact
`URIRef`, `BNode` and `Literal` instances, no user code runs while the graph is
read. The store's dictionaries and a Python `set` deduplicate with the same
`__hash__`/`__eq__`, so the copied triples are exactly the rows those accessors
yield, and nothing can change them until validation returns.

## Decision

- `BooleanInput` reads an exact Memory-backed Graph directly from the store's
  per-context triple set (a copy, as `Memory.triples` iterates), converting each
  distinct IRI, blank-node and datatype receiver once per call, and builds the
  copy's six indexes with one bulk merge (`Dataset::bulk_insert`).
- Such an input is `exact` only when every term of every row is an exact RDFLib
  term instance. A foreign term ends the fast reader; the rest of the copy uses
  the checked generic path, and the input keeps the live authority.
- Validation of an exact input reads focus nodes and values from the copy, with
  the call's captured comparison policy and no source events, unless the copy
  holds canonical Boolean words or the call uses `abort_on_first`, whose first
  result follows the source's own focus order.
- No copy or flag outlives its call: mutation between calls is always observed.
  ADR 0091 keeps a copy only while its rows are provably the same objects.

## Consequences

Class-targeted validation of exact RDFLib graphs costs one copy plus native
evaluation. Reports, including the text report, are unchanged. Subclassed graphs,
other stores, term subclasses, Boolean words and `abort_on_first` keep every
existing live-source behavior.
