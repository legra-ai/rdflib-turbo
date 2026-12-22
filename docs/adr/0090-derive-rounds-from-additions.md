# ADR 0090: Derive later inference rounds from the previous round's additions

Status: Accepted

Extends ADR 0058, which scheduled clauses by changed predicate but still joined
the entire visible relation for every active clause.

## Defect

A closure publishes in rounds. Every round evaluated complete queries, so each
statement was concluded again in every round after the first. On 287,636 public
ontology statements the eight OWL 2 RL rounds examined 33.1 million catalogue
conclusions to publish 1.0 million new ones. Equality reflexivity and replacement
repeated the same full scans outside the catalogue. The cost grew when
generalized statements (ADRs 0053 and 0054) enlarged the relation being rescanned.

## Decision

A derivation whose premises were all visible in an earlier round was concluded in
that round. The first round evaluates the complete queries. Every later round
evaluates each flat clause once per body atom, with that atom restricted to the
statements the previous round published, and the remaining atoms joined against
the current graph through its indexes.

- The joins are lowered from the same validated rule definitions as the queries.
  `rdf-reasoning` stays the only source of the rules.
- Added statements that agree on the values the next atoms read share one lookup.
  Atoms of a rule are ordered by how many of their terms are already bound.
- A complete round is published before the next one reads it. The conclusions of
  each round, and so the closure, its round count and the publication order, equal
  those of complete evaluation.
- Statements a call publishes but does not read, as with a separate source and
  destination, are never premises.
- Clauses over virtual relations, such as list membership, keep the predicate
  schedule of ADR 0058. Cardinality queries, intersections, chains, keys and
  diagnostics run as before.
- Equality symmetry and transitivity run again only when an added equality can
  combine with another one. A term that is equal only to itself has neither.

The previous round's additions are retained until the next round is complete.
They are the heads the round already held, with every distinct term stored once;
indexes over them hold references. No second relation or base copy exists.

A membership test over the union of all graphs probes the default graph and the
destination as exact statements before it walks a term's chain.

## Evidence

Regressions compare every round with complete evaluation on generated graphs over
the whole flat vocabulary, with literals, blank nodes and statements that arrive
in later rounds, and bound the rows one added statement may read.
