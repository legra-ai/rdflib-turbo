# ADR 0089: Select ordinary or generalized inference output

Status: Accepted. The default is `ordinary`; see Rollout.

Amends ADRs 0008, 0035 and 0038 on what a destination receives. ADRs 0053 and
0054 keep their execution contract.

## Defect

RDF 1.1 and 1.2 allow only an IRI or a blank node as a subject. The closure
derives generalized statements with literal subjects, such as
`"lit" owl:sameAs "lit"`, because dropping them during the closure loses valid
ordinary conclusions. Since ADR 0065 admitted generalized terms to native
storage, those intermediates are also left in the caller's destination. On 533
public ontology files (287,636 statements) OWL-RL writes 308,979 of them among
1,287,095 statements. They cannot be serialized as RDF.

RDFS inference into a separate destination also repeats every asserted statement
with a literal object, and optional axioms repeat asserted axioms. The README
promised only new facts; ADRs 0035 and 0038 allowed the repetition.

Both behaviours reproduce the Python reference (owlrl 7.6.2), and owlrl-turbo and
pyshacl-turbo promise the reference's output.

## Decision

`infer` and `infer_delta` on Dataset, Graph, Store and Transaction take
`output`, an `InferenceOutput`:

- `ORDINARY`: the destination receives only new RDF facts: no statement this
  call derived with a literal subject, and no statement the call already read
  from its source or destination, whether an asserted fact or an optional axiom.
- `GENERALIZED`: the destination receives what the reference writes.

The closure is identical for both. Generalized statements are derived, staged
and read by later rounds as before. At the end of a successful closure, ordinary
output withdraws exactly the literal-subject statements that this call added.
A caller's own generalized statements are never removed, and a withdrawn
statement appears in no returned delta. Withdrawal happens in the inference
transaction, so no reader observes it, and failure rolls everything back.

The restricted numeric mode derives only statements with literal subjects, so
its ordinary output is empty apart from diagnostics. Select `GENERALIZED` there.

Ordinary output says nothing about predicates. Existing rules for blank and
literal predicates (ADRs 0053 and 0065) apply to both outputs.

Private native entry points used by the companions (`_capture_changes`,
`NativeStore._infer_changes`, `NativeStore.infer`) and SHACL pre-inference keep
generalized output unless they select otherwise.

SHACL rules keep the same boundary. What a rule says about a literal is read by the
later rules and the validation of that call, as in pySHACL, because it can decide
whether data conforms. It is never written to the caller's graph or to the result of
`shacl_rules`, and a warning for each rule says what was left out. These facts have a
place of their own in the call, so rules without them read the same relation as before.

## Rollout

The intended default is `ORDINARY`. Published owlrl-turbo and pyshacl-turbo
releases call the public `infer` without `output` and accept every later
rdflib-turbo release, so changing the default changes their output in an existing
installation. The option therefore ships first with the previous default, the
companions then select `GENERALIZED` explicitly and require this release, and
the default changes only by a separate decision about older companion releases.

That decision is taken: the default is now `ORDINARY` for `infer` and
`infer_delta` on Dataset, Graph, Store and Transaction. It is safe for the
companions because:

- owlrl-turbo 0.2.5 and later and pyshacl-turbo 0.10.34 and later pass
  `output=InferenceOutput.GENERALIZED` explicitly, so the default does not reach
  them;
- SHACL pre-inference selects generalized output in the engine itself, whatever
  the public default;
- every older companion release, which called `infer` without `output`
  (owlrl-turbo 0.2.4 and older, pyshacl-turbo 0.10.33 and older), is deleted
  from PyPI and can no longer be installed with this release.

The private native entry points keep generalized output, as above.
