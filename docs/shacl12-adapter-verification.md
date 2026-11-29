# SHACL 1.2 native adapter verification

The opt-in `pyshacl-turbo-engine/shacl12-inference` Cargo feature verifies the
released `inference-engine` scheduling controller against this provider's
exact-term graph and query implementation. Published Python wheels do **not**
enable it. There is no new Python invocation or standards-support claim.

This is a bounded native adapter probe toward the acceptance contract in
pyshacl-turbo, following [ADR 0079](adr/0079-move-internals-onto-shared-model-crates.md).
It does not switch the existing reasoner, implement the migration's term bridge,
replace Datalog lowering, or promote a profile without its correctness and
performance gates. SHACL-AF retains its existing compiler and semantics.

The probe compiles global SPARQL CONSTRUCT rules, using the shared checked
`ConstructQuery`, `RuleNumber` and `RuleSchedule` declarations. The released
controller owns exact layer/order comparisons, run-once phases and fixed points.
All queries are parsed before execution. Unsupported required constructs fail
during preflight; they never select the AF evaluator.

Evaluation borrows the caller's pinned base and retains named-graph contexts.
Each phase pins an MVCC view of the attempt's inferred relation. Candidates go
into separate indexed staging, so same-order rules cannot observe one another's
pending output. A successful call returns only inferred triples. The base is
never mutated, and any failure discards all earlier phases too.

Staging is bounded by explicit work and inferred-output limits. Query pattern
probes, streamed rows and candidate triples charge the work budget. Cancellation
is checked at query reads, candidates, merges and controller boundaries. These
are cooperative limits: they do not preempt a long-running scalar SPARQL
operation or allocations inside the query optimizer. This limitation prevents
treating the probe as the production processor required by the acceptance
contract.

The original W3C `same-order.ttl` is included unchanged with revision, SHA-256
and license. Its two global rules execute through the actual native adapter,
and their output is checked against the fixture's original expected RDF list.
Other regressions cover fractional layers, run-once blank creation, rollback,
work exhaustion without output, named-graph selection and literal spelling.
This one fixture is evidence for that behavior, not the complete Infer suite.

Run the opt-in checks with:

```sh
cargo test --locked -p pyshacl-turbo-engine --features shacl12-inference --test shacl12_inference
```

Shape targeting and conditions, TripleRules and node expressions, custom SHACL functions, templates,
rule-set selection, derived/temporary triples and source-rule provenance remain
unimplemented in this probe. Production adoption also requires the ADR's shared
term/storage bridge, Datalog integration, complete applicable W3C grading,
existing compatibility checks and measured wheel/performance gates.

The structural shape reader also retains Core 1.2 `sh:condition` metadata on
node and property declarations. Ordinary pySHACL-profile validation continues
to treat these newer shape declarations as annotations (ADR 0078); this is
separate from AF rule conditions and from the opt-in inference probe's
unsupported-required-condition preflight. Updating model versions changes none
of those execution policies or the borrowed/indexed graph boundaries.

Supplementary SHACL performance measurements must preserve both the audited SDK
pair and one identical pure facade. The input preparation command authenticates
successful public runs 46310648923 (SDK A/B) and 46290273253 (frozen facade):

```sh
uv run --no-project --python 3.13.18 python scripts/shacl_comparison_inputs.py --output /absolute/new/evidence-directory
```

It retains each original ZIP, its GitHub digest and workflow receipt, and safely
extracts the inputs. It rejects a changed workflow revision, repository, event,
failed run, expired or ambiguous artifact, changed ZIP or unsafe path. The output
must be new; an existing directory is an error. Expired inputs require a newly
audited comparison rather than a registry substitution. This command establishes
artifact provenance only: installed facade/provider binding, report oracles,
SHACL timings and all ADR 0079 performance gates remain separate requirements.
The original inference replay verifier and its stricter historical contract are
unchanged.
