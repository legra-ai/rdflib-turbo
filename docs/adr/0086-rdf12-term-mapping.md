# ADR 0086: Map RDF 1.2 terms to typed rdflib-turbo terms

Status: Accepted; PH-20, on the ADR 0079 storage boundary

## Context

The vendored Oxigraph stack implements RDF 1.2 behind its `rdf-12` features
(`oxrdf`, `oxrdfio`, `oxigraph`; `sparql-12` for `spargebra`, `sparopt` and
`spareval`). RDF 1.2 adds three things the RDF 1.1 build rejects:

1. triple terms, `<<( s p o )>>`, with reifiers (`<< s p o ~ r >>`) and
   annotation syntax (`s p o {| q v |}`) in Turtle and TriG;
2. the `VERSION` / `@version` directive;
3. base-direction literals, `"text"@ar--rtl`, of datatype `rdf:dirLangString`.

RDFLib 7.x, the reference this package is a drop-in for, has neither a triple
term nor a base direction on `Literal`. Its `Literal` constructor rejects the
language tag `ar--rtl`. There is no RDFLib type to map these terms to.

## Decision

1. **The whole native stack runs with RDF 1.2.** The root crate enables
   `oxigraph/rdf-12`, `oxrdf/rdf-12` and `sparql-12`; `turbo-store` and the
   SHACL engine enable the same features so every crate agrees on one term
   model. Parsers accept RDF 1.2 syntax; RDF 1.1 documents parse exactly as
   before (the RDF 1.1 conformance suites stay complete).
2. **Typed Python terms.** `rdflib_turbo` defines, and returns from every
   read, query and parse:
   - `TripleTerm(subject, predicate, object)`, a `rdflib.term.Identifier`.
     Its string value is the N-Triples 1.2 form; equality and hashing follow
     its components. The subject is a `URIRef` or `BNode`, the predicate a
     `URIRef`; the object may itself be a `TripleTerm`.
   - `DirectionalLiteral(lexical, lang, direction)`, a `rdflib.Literal`
     subclass with a `direction` of `BaseDirection.LTR` or `BaseDirection.RTL`.
     Like RDFLib's language-tagged literals its `datatype` is `None` (the RDF
     datatype is `rdf:dirLangString`). Equality, hashing and `eq` include the
     direction, so `"x"@ar`, `"x"@ar--ltr` and `"x"@ar--rtl` are distinct.
   Both are `rdflib.term.Node` instances, so they work wherever RDFLib accepts
   a node, including plain RDFLib graphs. Reifiers and annotations are not
   separate terms: the parser expands them into `rdf:reifies` statements whose
   object is a `TripleTerm`, as RDF 1.2 Concepts defines.
3. **The import alias does not add names to `rdflib`** (ADR 0081's closed
   overlay set). With the alias on, `rdflib.Graph()` is a turbo graph, so
   RDF 1.2 data read through `import rdflib` yields these `rdflib_turbo`
   terms; import the classes from `rdflib_turbo`.
4. **One typed transport.** Native and Python exchange RDF 1.2 terms in the
   SPARQL 1.2 Results JSON term shape: `{"type": "triple", "value":
   {"subject", "predicate", "object"}}` and a literal's `"its:dir"`. Term
   tuples carry a triple term as kind `triple` with that JSON as its value,
   and a directional literal as kind `literal-ltr` / `literal-rtl`. Serde
   types (`rdf12::JsonTerm`, `store::input_triple::InputTriple`) own both
   directions; leaves reuse the RDF 1.1 validation unchanged.
5. **Bounded nesting.** Triple terms nest only in object position. Parsing,
   Python-to-native and native-to-Python conversion all refuse nesting deeper
   than `rdf_structural_model::MAX_TRIPLE_TERM_DEPTH` (32), the model's own
   bound, with `TripleTermNestingError` (a `ValueError`). The check walks the
   object chain iteratively. Python exposes the bound as
   `rdflib_turbo.MAX_TRIPLE_TERM_DEPTH`.
6. **Never lose information silently.** A path whose transport has no RDF 1.2
   form fails with a typed error instead of dropping structure:
   `UnrepresentableTermError` (a `NotImplementedError`) for SHACL report
   records and RDFLib prepared-query algebra, and `NotImplementedError` from
   the SHACL bindings' RDF 1.1 result records. A triple term is none of the
   six SHACL node kinds. SPARQL results in JSON and XML carry both terms in their SPARQL 1.2
   form. Our queries return `rdflib_turbo.Result`, a subclass of RDFLib's `Result` that
   chooses our readers and writers for these two formats. They are registered with RDFLib only
   under names of their own, as our graph writers are, so RDFLib's own results stay the same.
7. **Exact terms (ADRs 0006, 0014).** Lexical forms inside triple terms are
   stored and returned exactly, and so are language tags, exactly as for
   RDF 1.1 literals (ADR 0097). RDFC-1.0 canonical N-Quads (ADR 0080) write triple terms
   and directional literals in their N-Quads 1.2 form, with blank nodes inside
   triple terms labelled by the same canonical issuer.

8. **Interned triple terms in storage.** Upstream encodes a stored triple
   term as `EncodedTerm::Triple(Arc<_>)`; the `Arc` gives every encoded term
   drop glue and cost about 30% on full scans of RDF 1.1 data. The vendored
   store instead interns a triple term in its dictionary under the hash of
   its canonical binary encoding (`vendor/oxigraph-0.5.13/TURBO-PATCH.md`),
   so `EncodedTerm` stays plain data and RDF 1.1 workloads keep main's speed
   (ADR 0079's 5% budget).

## Consequences

- The W3C RDF 1.2 Turtle, TriG, N-Triples and N-Quads suites are graded in
  the ratchet; the remaining failures carry typed reasons in
  `tests/conformance-baseline.json`.
- RDFLib operations that build a new `Literal` from a `DirectionalLiteral`
  (`+`, `normalize`) return a plain `Literal`, as RDFLib defines them.
- SHACL validation of data containing RDF 1.2 terms fails explicitly where a
  report or result would have to carry such a term; SHACL 1.2 triple-term
  support is a separate decision.
