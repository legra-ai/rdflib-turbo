# Exact term bridge

`crates/store-bridge` is an internal, unpublished adapter library implementing
the term-conversion portion of ADR 0079 slice 2. No production caller uses it
yet. Storage ports, snapshot integration and the correctness/performance gates
remain necessary before completing that slice or changing engine boundaries.

The adapter consumes published `rdf-structural-model =0.7.6`. Atomic projections
use its checked `TermView` values. Triple projections carry a private native
handle tied to the source lifetime; child terms are checked lazily without
allocating a boxed model tree. Owned conversion copies one term under explicit
depth and total copied-text limits. Limits reject depth above 128 to bound
recursive stack use. No dataset-wide identity map or cache is created.

The exact profile selects `ExactExtension::SimpleString` to distinguish a
simple string from an explicitly typed `xsd:string` literal. Standard RDF term
equality alone cannot preserve that RDFLib presentation distinction. Typed
literals retain lexical spelling, including ill-typed values. Language spelling
and RDF 1.2 direction are preserved without native constructor lowercasing.

Blank nodes belong to a caller-selected checked scope IRI. A model blank from
another scope fails on encoding; labels are never rewritten. Native invalid
IRIs and malformed literal metadata fail explicitly at the checked boundary.
Generalized outer positions can reuse the term converter without imposing RDF
subject/predicate rules. Nested native triples still require IRI/blank subjects
and IRI predicates; unsupported generalized nested positions fail explicitly.
This does not claim the backend stores every generalized shared-model value.

`make test-store-bridge` runs lexical property tests, exact identity and scope
tests, owned budget errors, and allocation accounting for borrowed atomic and
32-level nested reads. The separate manifest follows `tests/store-contract`:
its opt-in `rdf-12` build verifies triple and directional terms. The production
parser, store and SPARQL callers run with RDF 1.2 since ADR 0086. The adapter is not linked
into wheels; adoption must align the production model dependencies and pass
the ADR's compatibility, performance and wheel gates first.
