# ADR 0082: Stage pySHACL ontology inoculation on the borrowed native owner

Status: Accepted

## Context

pySHACL 0.40.2 `Validator.mix_in_ontology` (and `RuleExpandRunner`) copies an
`ont_graph` into the data graph before pre-inference and validation. The copy
(`pyshacl/rdfutil/inoculate.py`) is selective: every subject typed with one of
the RDFS/OWL class terms (a blank subject brings its whole description), every
statement whose predicate is an RDFS/OWL schema property, the full description
of each explicit `owl:NamedIndividual`, and every statement that has such an
individual as its object. The ontology is read as the union of its graphs. The
destination is the data graph itself for a Graph and the named graph
`urn:pyshacl:inoculation` for a Dataset. Ontology prefixes that the data graph
does not bind are bound on it. Without `inplace` the copy, the bindings and any
pre-inference go to a clone; with `inplace` the caller's graph receives them.

pyshacl-turbo implemented this only for serialized inputs. For a native Graph,
Dataset, Store or Transaction it raised `NotImplementedError`, which the
rdflib import alias (ADR 0081) turned into a drop-in gap: `rdflib.Graph()` is
native by default.

## Decision

Inoculation is a private stage of borrowed validation, in the ADR 0079
transaction model, never a copy of the data:

- `rdflib_turbo._inoculation.OntologyInoculation` parses one flattened
  N-Triples ontology document once (native `Inoculation`) and carries its
  prefixes. `_validate_shared_shapes(program, settings, inplace, ontology)` on
  every native owner accepts it.
- The engine's `inoculate_into` streams the inoculated statements; they are
  staged in a `BorrowedInference` overlay over the owner's committed snapshot
  or open transaction, in `urn:pyshacl:inoculation` (unscoped) or the selected
  Graph's scope. Pre-inference runs over that overlay, then validation.
- Without `inplace` the overlay and its bindings are discarded; the owner is not
  written. With `inplace` the staged rows are part of the validation delta and
  publish atomically with inference and rule output when the report is
  accepted; missing ontology prefixes are bound on the Graph. A failure rolls
  the transaction back.
- Memory is bounded by the ontology plus the staged copy. The data graph is
  never cloned or serialized.

## Consequences

`pyshacl.validate(rdflib.Graph(), ont_graph=..., inference=...)` gives
pySHACL-identical results on native owners with every inference mode and both
`inplace` values. Native `shacl_rules` stages the same inoculation before its
pre-inference and rules (ADR 0083).
