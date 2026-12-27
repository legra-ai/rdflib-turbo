# ADR 0093: Read and write RDF with our own codecs

Status: Accepted; approved by the owner on 2026-12-25

Replaces ADR 0079. Extends ADRs 0024, 0071 and 0086.

## Context

ADR 0079 moved the models to shared crates and left parsers and serializers in
the Oxigraph fork, because no crate of ours parsed RDF documents. Its exit
clause asked for a new record with its own evidence. Since then the codec crates
`rdf-line-codec`, `rdf-turtle-codec`, `rdf-xml-codec` and `rdf-jsonld-codec`
have been published. On 24 December 2026 they were compared with the fork's
parsers on this package's own term types:

- On documents of 17,000 statements and more, every codec used less CPU: 1.1 to
  3.9 times less for parsing. Writing was faster in every syntax except RDF/XML,
  whose writer has since gained borrowed input.
- They agreed on 1,365 of 1,367 vendored W3C files. The two differences were a
  codec defect, since fixed, and the N-Triples 1.2 `VERSION` line, which only
  the codec accepts.

## Decision

**Our codecs read and write RDF documents.** Oxigraph stays as the store and
the SPARQL engine. In tests, its parsers and serializers stay as an independent
check of the codecs.

1. **One crate owns documents.** `crates/rdf-io` offers `DocumentParser` and
   `DocumentWriter` over `RdfSyntax`. No other runtime code names a codec or
   `oxigraph::io`.
2. **Terms stay exact.** The codecs treat `"a"` and `"a"^^xsd:string` as one
   term. RDFLib and our store do not. The codecs report beside each statement
   whether its datatype was written, and take the same fact when writing. The
   bridge carries it both ways, also for the literal inside triple terms. Codec
   terms are never compared or deduplicated.
3. **Blank nodes.** A renamed node's identity is a 124-bit keyed hash of its
   label, under keys that differ for each parse. When labels are kept, only
   nodes that the document names keep them.
4. **Polled in place.** The codecs are asynchronous. A document in memory is
   always ready, so the calling thread polls the codec without a runtime, a
   second thread or the interpreter lock. A codec's buffers serve the next
   document.
5. **ADR 0024 holds.** One statement at a time enters the insertion journal
   under the write lock. An error drops the journal.
6. **ADR 0071 holds.** Whether a caller's own `add` is the sink is decided
   before parsing. The codecs sit behind that choice.
7. **ADR 0086 holds.** Triple terms nest 32 deep at most, and deeper ones raise
   `TripleTermNestingError`.
8. **N3 input is the exception.** No codec reads N3 yet. `crates/rdf-io/src/n3.rs`
   calls `oxttl`'s N3 parser and is its only user, so a codec can replace it.
   N3 output is Turtle. `tests/test_n3_behaviour.py` records what N3 input gives
   today, including where it differs from RDFLib: a `Graph` refuses a
   formula that has statements, because it would lose them, and variables are
   refused. The new parser's changes will show
   there.
9. **No syntax gets slower.** Each syntax moves on its own, after CPU and
   instruction counts for parsing into the store and for writing are no worse
   than the previous release. A syntax that is slower, or that fails a
   compatibility test, stays on Oxigraph until its codec is fixed.
10. **RDFLib decides how JSON-LD is read.** Where RDFLib differs from the JSON-LD
    1.1 specification, the codec's options for RDFLib are on, although fewer
    W3C tests pass. What still differs from RDFLib is in the README and in
    `tests/test_json_ld_rdflib_differences.py`, each with its reason. A term
    without a valid IRI is never ignored in silence: that gives a warning in the
    `rdflib_turbo` log, or an error.

## What stays from ADR 0079

- Models come from the shared crates: terms from rdf-structural-model, rules
  from rdf-reasoning and datalog-structural-model, shapes from
  shacl-structural-model. `Cargo.lock` holds one version of each.
- Storage, transactions, borrowed views and SPARQL evaluation stay on the
  Oxigraph fork, behind the `turbo-store` boundary. A store of our own is
  considered only when the fork blocks a requirement.
- Rule definitions belong to rdf-reasoning. Tuned kernels may execute them when
  a differential test shows the same closure. inference-engine takes over a
  profile only when it meets that profile's budget.
- SHACL-AF rules keep pySHACL's order and iteration. SHACL 1.2 rules are lowered
  to Datalog.
- The gates: conformance baselines never get worse, ledgers reconcile exactly,
  and a change costs at most 5% CPU or memory on the published benchmarks.

## Consequences

- `VERSION` lines in N-Triples 1.2 are accepted.
- The text of parser errors changes. It names the line and byte.
- While the move was under way, the wheel held two parsers per syntax. It now
  holds the codecs and oxttl's N3 parser. The fork's `document-io` feature
  compiles its other parsers and its serializers for tests only.
