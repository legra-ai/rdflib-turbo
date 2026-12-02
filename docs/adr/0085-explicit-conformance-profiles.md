# ADR 0085: Select explicit, versioned conformance profiles

Status: Accepted by the owner's merge on 2026-12-02; runtime delivery is staged

## Context and authorized scope

On 2026-12-01 the owner requested one configuration-string contract across
rdflib-turbo, owlrl-turbo and pyshacl-turbo. A caller must be able to request
exact compatibility with specified reference packages, including their
anomalies, or specified RDF, SPARQL and SHACL standards levels.

The packages share one native provider (ADRs 0068 and 0079). Their existing
behaviour includes both reference quirks and intentional corrections. For
example, ADR 0041 follows owlrl's Python-value substitution in standalone RDFS,
whereas ADR 0083 follows pySHACL's omission of that preparation stage. These
are distinct contracts. A single unversioned `strict` boolean cannot identify
the requested contract, and current behaviour cannot be relabelled exact
reference compatibility while intentional divergences remain.

RDF 1.2 Concepts, SPARQL 1.2 Query and SHACL 1.2 Core currently identify
different dated documents:

- [RDF 1.2 Concepts, 2026-11-16 Candidate Recommendation Draft](https://www.w3.org/TR/2026/CRD-rdf12-concepts-20261116/).
- [SPARQL 1.2 Query, 2026-12-01 Working Draft](https://www.w3.org/TR/2026/WD-sparql12-query-20261201/).
- [SHACL 1.2 Core, 2026-11-26 Working Draft](https://www.w3.org/TR/2026/WD-shacl12-core-20261126/).

SHACL Core, SPARQL constraints, AF rules and 1.2 inference rules are separate
modules. Likewise, an RDF data-model version does not itself select an RDFS
entailment regime, OWL profile, concrete syntax or SPARQL Update semantics.

This proposal defines selection, ownership and activation gates. It does not
establish that any complete new standards level is already implemented.

## Proposed public contract

Use the keyword `conformance` throughout the Python packages. It accepts a
string and resolves to the provider's immutable typed configuration. CLI
entry points expose the same selection as `--conformance`; there is no
process-wide mutable setting or automatic environment-based selection.

Proposed examples, **not currently executable API**:

```python
from rdflib_turbo import Graph
from owlrl_turbo import expand
from pyshacl_turbo import validate

compat = "compat=rdflib@7.6.0,owlrl@7.6.2,pyshacl@0.40.2"
graph = Graph(conformance=compat)
expand(graph, inference="rdfs", conformance=compat)
validate(graph, shacl_graph=shapes, conformance=compat)

standards = (
    "rdf=1.2@2026-11-16;"
    "sparql-query=1.2@2026-12-01;"
    "shacl-core=1.2@2026-11-26"
)
validate(data, shacl_graph=shapes, conformance=standards)
```

The standards example illustrates a requested module vector. It must fail
explicitly until the selected complete levels have passed their activation
gates. It does not enable RDFS, OWL, SPARQL Update, AF or inference rules.

### Grammar and resolution

Three forms are distinct:

1. `current`: preserve the release's existing behaviour and its published
   divergence ledger. Omitted configuration selects this form. Resolve it
   immediately to a release-specific policy identity; never call it an exact
   compatibility or full standards certificate.
2. `compat=...`: a complete, versioned reference bundle. The three component
   names in the example are the closed initial vocabulary. Package versions
   identify the reference implementations, not the turbo distribution versions.
   The bundle is shared across all three packages, so SHACL preparation and
   standalone reasoning do not accidentally choose different reference cohorts.
3. A standards module vector, separated by semicolons. Initial module keys are
   `rdf`, `rdfs`, `owl`, `sparql-query`, `sparql-update`, `shacl-core`,
   `shacl-sparql`, `shacl-af` and `shacl-inference`. Values identify a defined
   version/profile; draft values additionally require a dated snapshot.

The native registry defines the permitted values and their normative document
URIs. A draft date is an identity lookup, not permission to fetch arbitrary
documents or change behaviour at runtime. Final Recommendations map to fixed
document identities too. There are no floating `latest`, `full` or `strict`
aliases and no implicit selection from the installed reference package version.

Verify the runtime dependencies and vendored helper identities actually used by
an exact profile against its tested cohort. A reference target does not require
installing that reference evaluator: its version identifies the oracle. An
incompatible used dependency is an explicit activation error, never an implicit
installation, upgrade or downgrade. Include relevant dependency identities in
the effective profile and its evidence.

Reject empty input, unknown keys or values, duplicate keys, duplicate reference
components, missing reference components, mixed compatibility/standards forms,
malformed versions/dates and incompatible module combinations. Reject profiles
longer than 1,024 UTF-8 bytes before parsing; the closed module vocabulary bounds
the parsed configuration independently of dataset size. ASCII whitespace around
separators may be ignored; case and version spellings are otherwise exact.

Missing standards modules are disabled, not silently filled from `current`.
An operation needing a disabled module fails. Validate dependency constraints
explicitly: a module that can construct RDF 1.2 terms cannot run against an
RDF 1.1-only owner. Specification-defined requirements determine these
constraints; do not infer that equal-looking version numbers always compose.

Canonicalize ordering for identity and cache comparison. Preserve the original
request separately for diagnostics. The effective identity includes resolved
normative documents, reference versions where applicable, semantic policy
revision and relevant provider capability/feature identity.

## Semantics selected by the profile

The selector affects execution, not just reporting:

| Area | Reference compatibility | Standards profile |
| --- | --- | --- |
| RDF term identity | Reproduce the selected reference identity/presentation contract | Apply the selected RDF term domain and equality, including simple-string identity and permitted triple positions |
| Literal values | Reproduce selected converter/cache/context quirks where the reference operation uses them | Use the selected datatype value domains; host-language equality is not a datatype interpretation |
| RDFS/OWL | Select the reference rule definitions and preparation policy, including known anomalies | Select the requested entailment regime and declared OWL profile; no inherited reference-only substitution rules |
| SPARQL | Reproduce the selected reference syntax, algebra, errors and builtins | Select the requested Query/Update grammar and evaluation rules |
| SHACL | Reproduce the reference targeting, preparation, rules, report and failure contracts | Select the specified Core/SPARQL/AF/inference modules and their ordering, expressions and result requirements |
| Unknown/unsupported constructs | Follow the selected reference's observable behaviour | Apply the selected specification's treatment; incomplete implementation is an explicit unsupported-capability error |

In particular, standards reasoning must not infer numeric datatype membership
for a boolean merely because a host language compares their values equal.
RDF term equality, datatype value equality and a reference's Python equality
are separate operations. Do not fix this by changing the shared compatibility
key for every mode or by coercing literal lexical forms.

Existing intentional corrections need explicit profile classification. A rule
cannot be simultaneously required for exact compatibility and intentionally
different from the selected reference. Preserve current behaviour under
`current`; exact compatibility must reproduce the selected reference even when
a standards profile should behave differently. Do not rewrite the old ledger
to pretend that the distinction disappeared.

## Ownership and propagation

The provider owns the parser, typed resolution, availability registry and
semantic dispatch. Both facades forward the same contract; they must not carry
independent parsers, private defaults or separate copies of the policy table.
Keep standards/rule declarations in the existing shared model/rule crates;
the profile selects them through native adapters, not a new evaluator.

Store/graph construction captures the RDF storage identity domain and relevant
query policy. Graph views, transactions, snapshots and copies inherit that
immutable owner policy. A view cannot reinterpret the same physical owner under
another term-identity policy. Moving data to another domain is an explicit
conversion to a different owner, with the conversion result/error contract
tested separately; it is never a hidden copy or an in-place profile change.

Validation and inference capture their module policy per operation. An explicit
operation selection must agree with the input owner's core term/query domain.
For ordinary RDFLib inputs, the existing explicit import boundary applies the
requested domain. Shared compiled shapes and prepared queries capture the
effective profile at compilation. Profile mismatches fail before execution;
recompilation is explicit, never an automatic fallback.

Include the effective policy identity in compiled-shape, target, query-plan and
other semantics-sensitive cache keys. Reusable snapshots retain their actual
owner policy; cached focus sets from another profile cannot be reused. Bindings,
result streams and reports retain the operation's effective identity for their
entire lifetime. No global state, graph-sized policy map or whole-store scan is
needed to select a profile.

Existing persistence format checks remain authoritative. A configuration string
does not change a persisted encoding, migrate data or authorize a new database.
Opening a handle does not prove all stored terms belong to its requested domain;
unsupported encountered terms fail explicitly. Never erase, flatten, normalize
away or silently omit a term merely to satisfy the requested level.

Preflight syntax, selected levels, availability and owner compatibility before
mutation, even for empty inputs. Runtime unsupported constructs or conversion
errors invalidate the whole staged operation through existing transaction and
rollback paths. There is no downgrade to an older standard, weaker profile,
`current`, Python evaluator or another package.

Existing options such as `advanced`, inference selectors and axiom flags must
be validated against the selected module vector. They cannot override its
normative meaning or silently enable disabled modules. Existing accepted options
keep their behaviour under `current`.

## Availability and evidence

Expose a common profile/capability report from the provider and all facades. It
states requested and effective identities, normative document/reference versions,
enabled modules, unavailable combinations and exact test/provenance identities.
An unsupported requested complete level raises a specific conformance error
with the unavailable module and supported alternatives. It does not return a
successful result labelled with an unimplemented profile.

Each registry entry distinguishes declared targets, implemented restricted
capabilities and an available complete profile. A restricted implementation may
have its own explicitly scoped name, but must not advertise the whole standard
version. Selecting a draft neither promotes it to a Recommendation nor implies
that an implementation is complete.

Activate exact-reference profiles only with differential evidence for the
declared API surface, including anomalous behaviours and errors. Intentional
differences cannot be waived into an exact profile. Activate complete standards
levels only after the corresponding pinned normative suites and integration
contracts pass. Known gaps, unexplained differences and expected failures do not
count as passing complete conformance. Preserve independently justified fixture
errata with their provenance rather than weakening assertions or denominators.

## Delivery and acceptance

Implement in separately reviewed slices:

1. Resolve this contract, module/reference registry and public keyword grammar.
2. Add the typed native parser/resolver, capability report and complete propagation
   across native owners and both facades. Prove early refusal and unchanged
   `current` behaviour; do not accept and ignore a configuration argument.
3. Implement actual reference/standards policy differences, starting with RDF
   identity and RDFS literal-domain behaviour, with synthetic failing regressions
   first. Test every owner, graph scope, transaction and rollback path.
4. Route query compilation/evaluation and SHACL compilation/preparation/execution
   through the same policy. Test cache/profile separation, snapshots, nested calls,
   report identity and mixed-profile refusals.
5. Complete and activate additional standards levels through their own gates.
   Full RDF/SPARQL/SHACL 1.2 remains dependent on the term/storage migration,
   syntax/evaluation and SHACL implementation work; a parser flag cannot replace it.

Every runtime slice requires the existing conformance, compatibility, performance
and wheel gates, including ordinary installed-wheel consumers. Keep compatibility
and standards tests separate and run both; neither may silently certify the other.
Use only public or synthetic fixtures. No customer identifiers, datasets,
measurements or screenshot content belong in code, documentation or PRs.

Publish the provider through its tested pipeline before updating facade dependency
requirements to an actual supporting release. Test immutable peer wheel cohorts;
do not guess a future version, add another publisher or interrupt an active
publication to install this feature. Module availability changes only when the
reviewed implementation and its evidence ship together.

This ADR's merge records the architecture decision. It is not delivery of the
configuration API or a claim of complete standards support.
