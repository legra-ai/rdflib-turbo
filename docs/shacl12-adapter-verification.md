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

The manual `Supplementary SHACL comparison` workflow runs the installed-wheel
measurements on Ubuntu 24.04 x86-64 with Python 3.13.18. It consumes the facade
artifact through its original provider revision in a private sibling namespace,
then installs each original SDK wheel with the same verified pure facade and
OWL companion. Registry versions and archive hashes must match the frozen
facade lock; paired runtime locks may differ only in the SDK wheel location and
its already verified hash. Source builds and reference aliases are disabled.

Eleven bounded rows reuse the original facade's `benchmarks/matrix.py` fixtures:
three shape-compilation sizes, ordinary and prepared validation, AF rules,
SPARQL patterns, 1,000-node RDFS/OWL-RL validation, and 10,000-node native parse /
inference / validation pipelines. Reference reports are generated separately;
every measured result must match the reference boolean and full report graph.
The original linear report oracle preserves duplicate result multiplicities.
Compilation excludes validation time; its resulting program is validated after
timing. Peak RSS includes prepared fixtures and the expected report graph.

Each row retains four fresh processes per arm in balanced order, all CPU/wall/RSS
samples, installed payload/fingerprint attestations, original ZIPs and runtime
locks. The existing 90-second / 1,280-MiB owned-child guards apply. Missing,
guarded or noisy samples are inconclusive; a complete median over 5% above base
is a regression. Neither outcome is reported as passing. This supplementary
pair measures the specific model-adoption commits, not later unrelated main
updates, historical reference speedups, wheel sizes on other platforms, or all
ADR 0079 gates.
