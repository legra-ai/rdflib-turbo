# ADR 0083: Follow pySHACL's preparation stages on native owners

Status: Accepted

## Context

With every turbo import alias on (ADR 0081), `rdflib.Graph()` is native, and
pySHACL 0.40.2's upstream suite exposed two preparation differences:

- pySHACL pre-inference runs `pyshacl.inference.CustomRDFSSemantics` for
  `rdfs`. It overrides owlrl's `RDFS_Semantics.one_time_rules` with a no-op, so
  it neither republishes literal-object statements in the destination (in a
  Dataset, `urn:pyshacl:inference`) nor copies them to literals of equal Python
  value (`0`, `false` and `0.0` compare equal in Python). Native SHACL
  pre-inference ran owlrl's RDFS, which does both (ADR 0041), and five SHACL
  core tests reported extra `sh:datatype` and `sh:uniqueLang` violations on the
  copies. pySHACL's `both` is owlrl's combined closure, whose one-time rules do
  not include these, so only `rdfs` differs.
- `RuleExpandRunner.run` inoculates `ont_graph` and pre-infers exactly like
  `Validator.run` before expanding rules. Native rule expansion rejected both.

## Decision

- `InferenceOptions` carries a typed `RdfsLiteralRules`. Public `infer` and
  owlrl-turbo keep `Published` (owlrl). SHACL pre-inference captures
  `InferenceOptions::pyshacl_pre_inference()`, which selects `Omitted`, on every
  native validation and rule path.
- `SharedShapes.prepare_rules_transaction(transaction, settings, graph, *,
  ontology)` accepts the validation settings' `inference` and an
  `OntologyInoculation`. Rule expansion runs through the same staged
  preparation as validation (`store::shacl_inference`, one `Phase` per
  operation): the inoculation overlay, the pre-inference overlay over it, then
  rules over both, all on the borrowed owner. The three deltas publish
  atomically on acceptance; a failure rolls the transaction back. Without
  `inplace` the caller's copy (a Graph copy or forked Store) receives them, as
  pySHACL's clone does. Missing ontology prefixes, and owlrl's `err` prefix
  when pre-inference reported errors, are bound as for in-place validation.
  The legacy `NativeDataset` rule path keeps rejecting pre-inference.

## Consequences

`pyshacl.shacl_rules` and in-place `pyshacl.validate` on native owners match
pySHACL with every inference mode, with and without `ont_graph`. The rule path
holds the ontology and the two staged overlays, never a copy of the data
(ADR 0082).
