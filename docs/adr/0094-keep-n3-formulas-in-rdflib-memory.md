# ADR 0094: Keep N3 formulas in RDFLib's Memory store

Status: Accepted; the owner chose the approach on 2026-12-27

Amends ADR 0093, point 8.

## Context

N3 has formulas (`{ ... }`) and variables (`?x`). RDFLib reads them as
`QuotedGraph` and `Variable` terms, and its Python `Memory` store keeps the
statements of a formula apart from the facts. The native store has neither.
Until now a `Graph` refused such a document, and a `Dataset` kept the statements
of a formula as an ordinary named graph, where they counted as facts.

Teaching the native store about formulas would touch its indexes, its SPARQL
engine and every algorithm on top, for documents that are rare. The owner chose
RDFLib's own `Memory` store for them instead: such a graph may be slower, and no
other graph may change.

A prototype was compared with RDFLib 7.6.0 on 66 operations: reading, SPARQL,
updates, all serializers, set operations, copies, `Dataset` views and shared
stores. It gave RDFLib's results. Speed was measured on 14 operations of ordinary
graphs and did not change.

## Decision

1. **The first formula or variable moves the store.** It may come from an N3
   document, from `add` with a `QuotedGraph` or `Variable`, or from a
   `QuotedGraph` that is made on the store. All rows, declared empty graphs and
   namespaces move to a new `Memory`. Nothing moves back: the graph stays slower,
   also after the formula is removed.
2. **The owner changes, not the store object.** `graph.store` stays the same
   object, and so do graph identifiers and namespace bindings. The `Store`
   behind it, which graphs and datasets share, becomes a `FormulaOwner`. So all
   graphs of one store move together, as they share one `Memory` in RDFLib.
3. **The move is one step.** A document is read to its end first. A native write
   transaction then holds off other writers while a private `Memory` is filled.
   Changing the class of the owner publishes it. An error before that leaves the
   native store as it was. Cursors that are open keep their snapshot. The native
   store closes before other writers can use it again, so no write is lost.
4. **Ordinary graphs do not pay.** There is no test on the paths that add, find
   or iterate. The native path raises when it meets a formula, a variable or a
   moved owner, and only then is the other path taken.
5. **N3 without formulas and variables stays native.** So do literal subjects,
   literal and blank predicates, `@forSome` and `@keywords`, because the native
   store has the terms they give. An empty formula is a formula, and moves.
6. **RDFLib's code runs on a moved graph.** SPARQL, SPARQL Update, set
   operations, serializers, comparison and pickling are RDFLib's own. Documents
   in other formats are still read by our codecs, and then added.
   `LOAD` opens addresses and files, as the owner decided on 2026-12-28.
   Three things in SPARQL are ours (`_formula_sparql.py`). `SERVICE` raises for
   now: RDFLib can join its answers to the wrong rows, and never asks a `SILENT`
   service. An unknown graph in `FROM` or `USING` is empty, as on a native graph.
   And updates change what they change on a native graph. RDFLib empties all
   graphs for `CLEAR DEFAULT`, and deletes and inserts for each solution in
   turn, so that swapping two values loses a statement. Only the `WHERE` of an
   update with `default_union=True` stays RDFLib's: it finds the union.
7. **What RDFLib does not have raises `FormulaGraphError`**, a
   `NotImplementedError`: explicit transactions, inference, SHACL rules,
   canonicalization, and the methods of a `Store` that has moved. The native
   handle of a moved owner always raises, so nothing can miss statements
   by accident. A persistent `Store` never moves, because `Memory` would lose
   its data: it refuses the formula.
8. **RDFLib decides scopes.** A blank node label belongs to its formula. `<=` is
   `log:implies` with its sides exchanged. `@forAll` gives a `Variable` with the
   part of the IRI after `#`. A name of `@forSome` is a blank node only in the
   formula that declares it.
9. **Validation gets the facts.** A formula is a blank node there, and its
   statements are no facts. The SHACL engine reads an N3 text that way, and
   pyshacl-turbo gets a native copy of a moved graph (`_facts.py`), in which
   variables are blank nodes too. pySHACL counts the statements as facts when it
   infers on a Dataset; we do not follow that.

## This changes what a Dataset does

Before, `Dataset.parse` put the statements of a formula in a named graph with a
blank node as its name. `quads()`, `len()` with `default_union`, inference and
validation saw them as facts, and the formula itself was a blank node. Now they
follow RDFLib: the term is a `QuotedGraph`, the statements are not in `quads()`
or in the union, and `graphs()` lists the formulas as `QuotedGraph` objects.
As in RDFLib, SPARQL `GRAPH ?g { ... }` still finds the statements of formulas.
`Store.parse`, which has no place for formulas, now refuses them.

## Consequences

- RDFLib's writers for formats other than N3 cannot write formulas. As in RDFLib,
  Turtle and N-Triples output then has names in braces that no parser reads,
  JSON-LD writes `null`, HexTuples leaves such statements out, and RDF/XML raises.
  Use N3 to keep them.
- SPARQL on a moved graph is as fast as RDFLib's, and updates are not atomic.
- pySHACL and owlrl accept such graphs. pyshacl-turbo validates their facts
  (point 9) and raises for SHACL rules. owlrl-turbo raises, as it already does for
  an RDFLib graph with formulas.
- `store.formula_aware` is true, as in RDFLib.
- N3 rules are read and written, not run.
