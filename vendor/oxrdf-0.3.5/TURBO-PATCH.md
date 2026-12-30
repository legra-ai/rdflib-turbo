# Local patch: optional RDFLib string term identity

Upstream: Oxigraph oxrdf 0.3.4, Apache-2.0/MIT, `lib/oxrdf` at
`0e81a29d27575ab69e7f85ea9c7f1058b277fcd0`. Original licenses retained.
The Cargo registry source is pinned in the workspace lockfile; this directory
replaces that version through `[patch.crates-io]`.

The opt-in `rdf-10-string-identity` feature preserves the existing String and
TypedLiteral variants when the explicit datatype is xsd:string. Constructors,
borrowed literals and Dataset interning retain the distinction. The new
`has_explicit_datatype` accessor exposes it without inventing private datatypes.
Datatype access still returns xsd:string for both forms. Without the feature,
the upstream RDF 1.1 identity behavior is unchanged.

pySHACL's RDFLib inputs distinguish plain strings from explicit xsd:string in
Core term comparisons. The engine enables the feature for that compatibility;
SPARQL value equality continues to treat both as equal, while sameTerm and
Dataset membership preserve their identities. Parsing and N-Quads serialization
retain explicit types. PyOxigraph Store input is adapted separately: its API
exposes all strings as explicit xsd:string and has already canonicalized terms.

Regressions: `tests/test_literal_identity.py`, `tests/test_dash_literals.py`,
`crates/engine/tests/pipeline.rs::plain_and_typed_strings_survive_dataset_round_trip`,
and `literal::tests::test_explicit_string_identity`. The unmodified upstream
simple-literal equality test remains active when the feature is disabled.

## Additive dataset transactions

`Dataset::insert_transaction` journals only new compact interned quad keys and
new interner entries. Its read-only dataset view and explicit insert/extend API
prevent unjournaled removals or clears. Commit retains insertions; guard drop
rolls back all indexes and newly interned terms, including during unwinding.
Snapshots cloned from its read view are independent. This local API is used by
native inference to preserve atomic failure without copying the existing six
indexes. See `dataset_transaction_tests.rs` and runtime ADR 0005. Original crate
archive hashes and licenses remain unchanged as source provenance.

## Shared immutable index records

The six Dataset BTreeSet indexes now reference one immutable interned quad record
through Arc rather than retaining six wide tuple copies. Index-specific wrappers
preserve the original comparator orders. Canonical GSPO probes borrow a stack
record; other range bounds are temporary. The insertion journal shares the same
record, and rollback removes all references before releasing interner entries.
Clones own independent trees and interners; canonicalization creates new mapped
records instead of mutating ordered keys. See runtime ADR 0026, the shared-index
vendor regressions and the required retained-heap allocation budget. Original
upstream archive and license bytes remain preserved as provenance.

Numeric blank-node decoding retains the encoded identity explicitly, including
zero, instead of reparsing its label. The maximum numeric range successor carries
into the next ordering region rather than saturating to the same lower bound.
Public constructor equality is unchanged. Dataset endpoint regressions cover
both zero identities, maximum/adjacent IDs, every pattern mask and exact lookup.

Dataset pattern iterators encode filters before returning so they borrow only
Dataset-owned terms. Fixed graph patterns select existing graph-scoped indexes
before decoding candidates; global patterns retain their original selection.
Lifetime, candidate-visit and observed-order regressions accompany ADR 0029.

## Adaptive change-only transaction undo

Dataset transactions retain the existing one-Arc-per-insertion journal until an
actual removal. They then track disjoint initially-absent and initially-present
record sets, preserving the first stored Arc. Rollback removes current aliases
before restoring original records, then releases newly interned dictionary words.
The delta iterator reads current records for initially absent/finally present
keys. No base copy, new index or dictionary GC is introduced. Regression tests
cover no-op deletion, add/remove/readd, original-Arc restoration across all six
indexes, graph-kind separation and unwinding with dictionary rollback.

## Explicit generalized in-memory dataset core

GeneralizedDataset owns the same six-index Dataset core without exposing strict
RDF readers. The112-byte common record accepts full-Term subjects and named
predicates; only non-IRI predicates allocate a boxed full-Term record. All index
comparisons, equality and hashing use borrowed typed role views, without unsafe
tuple projections or row filtering. Ordinary Dataset insertion/read APIs retain
their strict subject/predicate types. Canonicalization retains borrowed immutable
records rather than references to reconstructed tuple temporaries. Generalized
transactions use the same adaptive undo journal; no parser, generic CONSTRUCT,
Python ingress, garbage collection or raw-language spelling contract changes.

Generalized transaction predicate removal resumes through the existing POSG
ordering with one retained shared record. It journals only actual removals,
retains the additive journal when no predicate matches, and restores original
record identities before rollback releases newly interned words. No base relation
copy or extra index is created. Mandatory regressions cover graph kinds, all
pattern masks, current additions, original Arc restoration and predicate unwind.

The ordinary Boolean-assessment source component adds owner-checked immutable
QuadRecord leases over the same indexes/dictionary. A moved builder/frozen owner
uses a call-local provenance token; no Dataset/record persisted fields, new RDF
index, lexical mirror or format is added. Foreign cloned-owner leases fail before
metadata lookup; RDF key equality remains the full encoded record, not a pointer.

## Bounded RDFC-1.0 canonicalization

`Dataset::canonicalize_blank_nodes_within` takes a `CanonicalizationBudget`
and returns `CanonicalizationBudgetExceeded` once it is spent
(`dataset_canonical_budget.rs`). One unit is one Hash N-Degree Quads call or
one permutation of a related blank-node group; a group's `n!` permutations are
charged before `generate_permutations` allocates them, so a poison dataset
fails fast instead of running for factorial time and memory. `canonicalize`
and `canonicalize_blank_nodes` keep the upstream unlimited behaviour. The
runtime enables the existing `rdfc-10` feature for this API; see runtime ADR
0080 and `src/canonical/tests.rs`.

## Bulk index merge

`Dataset::bulk_insert` (and `DatasetLeaseBuilder::bulk_insert`) returns a guard
that interns facts as they arrive and, when it drops, sorts and deduplicates them
once and merges each of the six indexes with `BTreeSet::append` instead of six
searched B-tree insertions per fact (`dataset_bulk.rs`). The dataset is never
observable with interned but unindexed facts. RDFLib Graph input copies use it;
see runtime ADR 0088.

## The spelling of language tags (rdflib-turbo ADR 0097)

Literals keep a language tag as it was written. `Language` (`src/language.rs`) holds
it; equality, order and hash ignore the case of ASCII letters. `language_tag()` returns
it, and `language()` still returns the text. `TermRef::same_spelling`,
`TermRef::has_language_capitals` and `SpelledTerm`
tell two equal terms apart for caches of text. The interning tables have one entry for
each spelling, with one id for equal tags. `bulk_insert` sorts stably, so the first
spelling of a statement stays. `Dataset::canonicalize_blank_nodes` hashes literals with
their tag in lower case (`Literal::with_lower_case_language`), so equal datasets get the
same labels.
