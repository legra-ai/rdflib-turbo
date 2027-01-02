# rdflib-turbo

[![PyPI](https://img.shields.io/pypi/v/rdflib-turbo?style=flat)](https://pypi.org/project/rdflib-turbo/)
[![Tests and wheels](https://img.shields.io/github/actions/workflow/status/legra-ai/rdflib-turbo/ci.yml?branch=main&label=Tests%20and%20wheels&logo=github&style=flat)](https://github.com/legra-ai/rdflib-turbo/actions/workflows/ci.yml)
[![Python line coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Flegra-ai.github.io%2Frdflib-turbo%2Fpython-lines.json&style=flat)](https://legra-ai.github.io/rdflib-turbo/)
[![Python branch coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Flegra-ai.github.io%2Frdflib-turbo%2Fpython-branches.json&style=flat)](https://legra-ai.github.io/rdflib-turbo/)
[![Rust line coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Flegra-ai.github.io%2Frdflib-turbo%2Frust-lines.json&style=flat)](https://legra-ai.github.io/rdflib-turbo/)
[![Rust region coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Flegra-ai.github.io%2Frdflib-turbo%2Frust-regions.json&style=flat)](https://legra-ai.github.io/rdflib-turbo/)
[![Rust function coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Flegra-ai.github.io%2Frdflib-turbo%2Frust-functions.json&style=flat)](https://legra-ai.github.io/rdflib-turbo/)

## N3 formulas in a Dataset, changed in 0.2.55

A `Dataset` that reads an N3 formula (`{ ... }`) now gives what RDFLib gives. The
statements inside a formula are no facts any more:

```python
from rdflib_turbo import Dataset

dataset = Dataset()
dataset.parse(data="@prefix : <urn:e:> . :alice :says { :moon :madeOf :cheese } .", format="n3")

len(list(dataset.quads()))
# before: 2, with :moon :madeOf :cheese in a named graph
# now:    1, as in RDFLib: only :alice :says { ... }

statement = next(dataset.quads())
statement[2]
# before: a blank node, the name of that named graph
# now:    a QuotedGraph; iterate over it to get :moon :madeOf :cheese
```

`Graph` reads formulas too, and both read variables (`?x`). See
[N3 formulas and variables](#n3-formulas-and-variables).

## Performance

### Parsing, serialization and SPARQL

**Parsing 6×–12× and SPARQL 4×–13× faster than RDFLib**, with every parsed
dataset, serialization and query result identical.

| Operation | Nodes | RDFLib (ms) | rdflib-turbo (ms) | Speedup | RDFLib peak (MiB) | Turbo peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Parse Turtle | 1,000 | 64.80 | 6.70 | **9.7×** | 52.23 | 75.36 |
| Parse Turtle | 10,000 | 726.39 | 60.97 | **11.9×** | 100.85 | 94.26 |
| Parse N-Quads | 1,000 | 52.81 | 6.95 | **7.6×** | 53.60 | 76.32 |
| Parse N-Quads | 10,000 | 641.06 | 61.01 | **10.5×** | 127.53 | 113.99 |
| SPARQL SELECT with FILTER | 1,000 | 43.12 | 3.32 | **13.0×** | 64.34 | 78.18 |
| SPARQL SELECT with FILTER | 10,000 | 410.14 | 35.75 | **11.5×** | 114.55 | 96.71 |
| SPARQL CONSTRUCT | 1,000 | 15.68 | 2.29 | **6.9×** | 64.55 | 78.83 |
| SPARQL CONSTRUCT | 10,000 | 150.85 | 18.03 | **8.4×** | 118.57 | 114.93 |
| Serialize N-Triples | 1,000 | 7.47 | 8.65 | 0.86× | 52.34 | 75.38 |
| Serialize N-Triples | 10,000 | 95.23 | 84.47 | 1.13× | 104.67 | 94.27 |

**N-Triples serialization is not faster in this release**: about the same speed
as RDFLib. At 100 nodes (not shown; see the samples) parsing is 6.4–6.9× and
SPARQL 4.4–13× faster. rdflib-turbo uses **more peak memory at 1,000 nodes** and
less at 10,000 nodes in every operation.

Parsing builds a `Dataset` from a text document; queries and serialization run
on an already parsed dataset, and the timer includes consuming every result row.

Measured **17 December 2026** on a GitHub-hosted Ubuntu 24.04 x86-64 runner
(Intel Xeon 6975P-C, 4 vCPUs), CPython **3.15.2**, uv **0.13.7**. Originals:
**RDFLib 7.6.0 / OWL-RL 7.6.2 / pySHACL 0.40.2**. Turbo: **rdflib-turbo 0.2.4 /
owlrl-turbo 0.2.1 / pyshacl-turbo 0.10.27**. Each arm installs registry wheels
in its own isolated uv project. Times are medians of seven calls after one warmup;
inputs are rebuilt outside the timer. Peak memory is the median whole-process RSS
of three separate cold processes, including imports and retained results. Every
speedup requires complete, stable output equality with the original package.
These synthetic fixtures do not establish universal speedups.
See [all samples](https://github.com/legra-ai/pyshacl-turbo/blob/main/benchmarks/published-phases-2026-12-17.md),
[the raw evidence](https://github.com/legra-ai/pyshacl-turbo/raw/refs/heads/main/benchmarks/published-phases-2026-12-17.json.gz)
and [the measured run](https://github.com/legra-ai/pyshacl-turbo/actions/runs/49954772015).

### With the other turbo packages

[owlrl-turbo](https://github.com/legra-ai/owlrl-turbo#performance) infers
RDFS/OWL-RL closures on this native dataset 8–34× faster than OWL-RL, and
[pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo#performance) validates
it 5.2–90× faster than pySHACL on
[five realistic Core shape sets](https://github.com/legra-ai/pyshacl-turbo/blob/main/benchmarks/realistic-validation.md), and 238–378× faster on
SPARQL constraints (CPU time, rdflib-turbo 0.2.13 with pyshacl-turbo 0.10.31).
The two sections below measure all three packages used together.

### Load, infer and validate

**7.1×–29.9× faster across these six synthetic workloads**, using the published packages below.

Each run loads RDF, infers additional facts using RDFS or OWL-RL rules, then
checks the result against SHACL shapes. The turbo packages reuse the same
in-memory dataset across all three steps.

| Workflow | Python (s) | Turbo (s) | Speedup | Python peak (MiB) | Turbo peak (MiB) | Python CPU (s) | Turbo CPU (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| RDFS · 100 nodes | 0.058 | 0.008 | **7.3×** | 61.46 | 83.34 | 0.058 | 0.008 |
| OWL-RL · 100 nodes | 0.136 | 0.017 | **7.8×** | 61.64 | 84.57 | 0.136 | 0.017 |
| RDFS · 1,000 nodes | 0.592 | 0.051 | **11.5×** | 66.97 | 86.92 | 0.592 | 0.051 |
| OWL-RL · 1,000 nodes | 0.929 | 0.105 | **8.9×** | 68.11 | 88.19 | 0.929 | 0.105 |
| RDFS · 10,000 nodes | 16.383 | 0.547 | **29.9×** | 133.12 | 127.53 | 16.377 | 0.547 |
| OWL-RL · 10,000 nodes | 9.228 | 1.302 | **7.1×** | 142.30 | 119.67 | 9.226 | 1.302 |

Closures, including generalized RDF facts, report graphs and report text matched
for all six cases. Turbo uses **more peak memory on small inputs** (100 and
1,000 nodes). At 10,000 nodes it uses **4.2% less for RDFS** and **15.9% less for
OWL-RL**. These finite fixtures do not establish universal speedups or full API parity.

Measured **4 December 2026**, Ubuntu 24.04 x86-64 / Intel Xeon 6975P-C (4 vCPUs),
CPython **3.15.2**, uv **0.13.7**. Originals: **RDFLib 7.6.0 / OWL-RL 7.6.2 /
pySHACL 0.40.2**. Turbo: **rdflib-turbo 0.2.0a55 / owlrl-turbo 0.2.0a2 /
pyshacl-turbo 0.10.15**. Both arms install registry wheels in isolated uv projects.

Times are medians of seven retained calls after one warmup in a fresh worker per
case and arm. They include data parsing, inference and public validation/report
construction; imports and shapes parsing are outside timing. CPU time covers all
process threads. Peak RSS is the median of three separate cold processes, including
imports and retained results, captured before correctness encoding.

Eight supplementary literal-inference API cases report differences in return
values, containers or contexts; they have **no full-output speedup claim**.
See [all samples and comparisons](https://github.com/legra-ai/rdflib-turbo/blob/main/docs/benchmarks/published-trio-2026-12-04.json),
[the original compressed artifact, including complete outputs and locks](https://github.com/legra-ai/rdflib-turbo/raw/refs/heads/main/docs/parity-evidence/published-trio-2026-12-04.zip),
[the measured run](https://github.com/legra-ai/pyshacl-turbo/actions/runs/47277294327)
and [the exact harness](https://github.com/legra-ai/pyshacl-turbo/blob/32fe86ac5d83350e9a394d49cf1ee4ed3fe545d9/benchmarks/companions.py).


### Matched public Graph pipeline

**Parse → OWL-RL → SHACL: about 11× in this measured synthetic run.**
Both arms use public Graph APIs, expand into the same source Graph and validate
in place. The Turbo trio keeps one RDF dataset in memory throughout; a separate
[non-timed ownership regression](https://github.com/legra-ai/pyshacl-turbo/blob/main/tests/test_matched_graph_sampling.py)
checks the actual shared route without adding spies to timed children.

| 1,000-literal case | Python trio (ms) | Turbo trio (ms) | Time ratio | Python peak (MiB) | Turbo peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Literal reflexivity | 285.2 | 25.5 | 11.2× | 88.0 | 86.1 |
| Literal typing | 362.7 | 31.5 | 11.5× | 100.5 | 98.8 |

Measured **31 October 2026**, macOS 27.0.1 (arm64), CPython **3.13.16**, native uv **0.13.5**:
original registry wheels of **rdflib-turbo 0.2.0a23 / owlrl-turbo 0.2.0a1 /
pyshacl-turbo 0.7.1**, versus **RDFLib 7.6.0 / OWL-RL 7.6.2 / pySHACL 0.40.1**.
These are medians of five fresh children per arm after a separate warmup.
The total includes Graph construction/parsing, OWL-RL closure construction/expansion and public
validation/report construction; imports, fixture text and SHAPES preparation are
outside. Complete scoped/generalized facts, literal metadata, report/text,
namespace/effect/flag gates passed for `rdflib.NORMALIZE_LITERALS=True`.
The separate `NORMALIZE_LITERALS=False` check differs in a global-setting side
effect and has no performance ratio.

Peak RSS is absolute whole-process memory captured before correctness encoding;
it includes imports, setup and retained results. This single-host result is not
a universal speed or memory claim. See the portable
[numeric provenance](https://github.com/legra-ai/pyshacl-turbo/blob/main/benchmarks/matched-graph-macos-2026-10-31.json)
and [method/locked replay](https://github.com/legra-ai/pyshacl-turbo/blob/main/benchmarks/companions.md#matched-public-graph-pipelines).
From a pyshacl-turbo checkout, use a fresh output directory:

```sh
uv run --no-project --python 3.13.16 python -I -B benchmarks/matched_graph_driver.py \
    --cohort benchmarks/matched-graph-releases.json --roles baseline --widths 1000 \
    --repeats 5 --output benchmark-artifacts/matched-graph-readme
```

### Graph isomorphism

**`rdflib_turbo.compare.isomorphic` (native RDFC-1.0) against `rdflib.compare.isomorphic`.**
Each pair is one N-Triples document and a copy with every blank-node label renamed.

| Fixture | Triples | RDFLib 7.6.0 (ms) | rdflib-turbo (ms) | Speedup |
| --- | ---: | ---: | ---: | ---: |
| 300 blank-node records | 900 | 1,369.79 | 3.92 | 349.5× |
| 20 RDF lists of 25 cells | 1,020 | 2,761.03 | 5.06 | 545.5× |
| 3 unanchored 4-node rings | 12 | 65.13 | 0.32 | 204.1× |
| Ground triples only | 20,000 | 146.81 | 82.06 | 1.8× |

Measured **28 November 2026** on Apple M3 Max / macOS arm64, CPython **3.13.18**:
medians of five in-process calls after graph construction, with a local release
build of this branch. Reproduce with `scripts/benchmark_isomorphic.py`. RDFC-1.0
conformance is 86/86 on the vendored W3C rdf-canon suite (ADR 0080).

### Historical measurements and provenance

These earlier measurements are kept for provenance. The current release's
N-Triples serialization is measured [above](#parsing-serialization-and-sparql).

**N-Triples serialization: 4.4–4.9× faster than RDFLib on 100,000 synthetic triples.**
The candidate measured on **23 October 2026** at [`c196691`](https://github.com/legra-ai/rdflib-turbo/commit/c1966915fb9c50a902eab729bb7bfd694c513490)
serializes directly from the selected native graph and returns UTF-8 bytes without
a Python Unicode copy. It preserves RDFLib's URI rejection and caught-transaction
behavior; the corrected implementation is measured below.

| Output | RDFLib 7.6.0 (ms) | Published turbo 0.2.0a14 (ms) | Candidate c196691 (ms) | RDFLib peak (MB) | Published peak (MB) | Candidate peak (MB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `str` | 484.21 | 651.83 | **110.14** | 339.09 | 294.45 | **290.59** |
| UTF-8 `bytes` | 505.74 | 680.75 | **104.21** | 301.22 | 262.56 | **257.28** |

Measured on macOS ARM64 with CPython 3.13.16 on 23 October 2026: medians of six
rotated cold processes per case, using the published baseline wheel and an
independently audited release build of the candidate. Timings cover serialization
only; whole-process peak RSS includes imports, input construction and retained
output, measured before correctness parsing (decimal MB). Complete exact-term
and blank-node-ID comparisons cover small/default/named/blank-graph controls;
the 100,000-triple cases use a matching streaming count/hash witness, which is
probabilistic rather than a complete row comparison. A separate 1,024-triple
Unicode test reduced Python-traced UTF-8 peak allocations from **177,730 to
48,461 bytes**, using the same cold child in both projects; that excludes native
allocations. These are synthetic NT-only
measurements, not end-to-end or universal speedup claims.
The shared host's one-minute load ranged from 16.05 to 25.26 and large-case CPU
variation from 1.3% to 12.6%; absolute timings reflect that load.
See [results and provenance](docs/benchmarks/nt-2026-10-23.json) and
[reproduction instructions](docs/benchmarks/nt-serialization.md).

Compare **RDFLib + OWL-RL + pySHACL** with
[rdflib-turbo](https://github.com/legra-ai/rdflib-turbo),
[owlrl-turbo](https://github.com/legra-ai/owlrl-turbo) and
[pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo) used together.
The Turbo pipeline keeps **one native dataset** through parsing, in-place
inference and SHACL validation.

**End-to-end measurements for 1,000 synthetic nodes:**

| Platform | Inference | Python trio (ms) | Turbo trio (ms) | Python peak (MiB) | Turbo peak (MiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| Linux x86-64 | RDFS | 522.5 | **47.6** | 47.15 | 68.66 |
| Linux x86-64 | OWL-RL | 801.3 | **56.4** | 48.69 | 69.29 |
| macOS ARM64 | RDFS | 702.8 | **80.7** | 55.38 | 59.94 |
| macOS ARM64 | OWL-RL | 1,028.5 | **72.5** | 55.91 | 60.42 |

**Turbo uses more memory in these runs: 8–46% higher whole-process peak RSS.**
Ordinary RDF inference closures and complete SHACL report graphs match.
Generalized RDF statements and report text differ, so these timings are
**not a full-output speedup claim** or a claim of complete drop-in parity.

Measured in CI on **21 October 2026**, using source-built wheels and Python 3.13:
`rdflib-turbo 0.2.0a7`, `owlrl-turbo 0.1.0a3`, `pyshacl-turbo 0.6.0` versus
`rdflib 7.6.0`, `owlrl 7.6.2`, `pyshacl 0.40.1`.
Times are medians of seven samples after warmup and include data parsing,
shape compilation, inference, validation and full report construction. Shapes
are parsed before timing. Memory is the median peak RSS of three fresh processes,
including the interpreter, imports and retained output. Shared CI hosts and small
synthetic cases do not establish universal speedups or large-dataset capacity.

See the complete [Linux measurements](https://github.com/legra-ai/pyshacl-turbo/blob/bc3082b44e680d8c8193407c2d1c826d80bc51d5/runs/39687798434-1/ubuntu-latest/releases.md),
[macOS measurements](https://github.com/legra-ai/pyshacl-turbo/blob/bc3082b44e680d8c8193407c2d1c826d80bc51d5/runs/39687798434-1/macos-latest/releases.md) and
[continuously recorded benchmark history](https://github.com/legra-ai/pyshacl-turbo/tree/benchmark-results)
for all samples, source identities, dependency locks and other dataset sizes.

## Overview

[Read the documentation](https://legra-ai.github.io/rdflib-turbo/): performance,
getting started, compatibility, graph APIs, persistence and architecture decisions.

Native RDF dataset runtime for Python, built on Oxigraph
and exact-term compatibility work extracted from pyshacl-turbo.

Companion turbo project documentation:
[pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo/blob/main/README.md) and
[owlrl-turbo](https://github.com/legra-ai/owlrl-turbo/blob/main/README.md).

```sh
uv add rdflib-turbo
```

```python
from rdflib_turbo import Dataset

# The data stays native between parsing, querying and owlrl-turbo inference.
data = Dataset().parse(data='<urn:alice> <urn:name> "Alice" .')
for row in data.query("SELECT ?name WHERE { <urn:alice> <urn:name> ?name }"):
    print(row.name)
print(data.serialize(format="nquads"))
```

The runtime provides native parsing and serialization, SELECT/ASK/CONSTRUCT/DESCRIBE,
exact literal spellings and datatype identity, named graphs, independent copies,
and explicit RDFLib conversion. Query results are RDFLib Result objects; returned
terms are Python RDFLib objects. Native operations release Python's GIL. A lock
covers each complete native read or write. Parsing and inference commit only on
success. Parsing separate documents gives blank nodes separate scopes.

Supported native format names: turtle, nt, nquads, trig, xml, n3, json-ld.
A JSON-LD document nests at most 2,048 JSON levels deep, and a deeper one raises
`ValueError`. A nested object or array is one level and a nested `@list` is two.
The text of the contexts in use at one time, and the text that `@vocab`, prefixes and
base IRIs add to names, may each take 16 MiB and another 32 bytes for each byte of
the document. More raises `ValueError` too.

**A document that needs far more work than its size raises `ValueError`.** Processing
the contexts may take 1,048,576 steps and two for each byte of the document, where one
term definition is about one step. Large vocabularies and a small `@context` in every
node fit. What does not fit is a large property-scoped or type-scoped context that is
processed again for thousands of nodes, because each node has a `@context` of its own.
Up to the limit, such a document can take about one second, and two more for each MB.

**A term whose IRI is not valid is ignored**, as in `{"@context": {"t": "x"}}` without a
`@vocab`. The rest of the document is read, without the statements that need the term.
The logger `rdflib_turbo` gets a warning with the position of up to five such terms, and
the number of others.

N3 input also accepts what RDFLib's N3 parser refuses: the RDF 1.2 syntax of Turtle, such
as `<<( ... )>>`, `{| ... |}` and `"text"@ar--rtl`; `PREFIX` and `BASE`; strings in single
quotes; `<-` before a predicate; and `[ id :name ... ]`. `Store.parse` raises `ValueError`
for formulas and variables: `Graph` and `Dataset` read them.
An undeclared `:x` is `<#x>` for the `@base` before it, as in RDFLib. If that base has a
fragment, `http://e/x#f`, it gives `http://e/x#x`; RDFLib gives `http://e/x#f#x`, which is no IRI.
Store accepts text, bytes or a local path; bytes and files are UTF-8, or for
RDF/XML in the encoding that they are in; its source URL and file-object
inputs are not implemented. Graph and Dataset use RDFLib input-source handling.
Dataset queries use the default graph unless `default_union=True` is selected.
With it, the `WHERE` of an update searches all graphs too, as in RDFLib. What an update inserts or
deletes without `GRAPH` is still only in the default graph.
Low-level Store serializers reject graph-only formats with named-graph data;
Graph and Dataset retain their RDFLib format semantics.

This is **not a complete drop-in RDFLib replacement**: unsupported RDFLib APIs
raise explicit errors (see below). Dataset and Graph provide inference/SHACL integration over the native
Store, which also supplies persistence, SPARQL Update and explicit transactions.
Dataset and StoreDataset name the same RDFLib Dataset facade. Arbitrary RDFLib
storage plugins are not provided. Functions of your own in SPARQL
[are called](https://github.com/legra-ai/rdflib-turbo#functions-of-your-own-in-sparql). RDFLib conversions
copy data and explicitly preserve caller blank-node identifiers. Query results are
eagerly materialized. Performance results apply to their recorded versions and
workloads; complete conformance is not claimed.

## Command line

rdflib-turbo ships native-backed counterparts of RDFLib's utility scripts:
`rdfpipe-turbo`, `sparqlquery-turbo`, `csv2rdf-turbo`, `rdf2dot-turbo`,
`rdfs2dot-turbo` and `rdfgraphisomorphism-turbo`. They take the same arguments
as the RDFLib originals.

Run one in an isolated [uv tool environment](https://docs.astral.sh/uv/guides/tools/):

```sh
uv tool run --from rdflib-turbo rdfpipe-turbo -i nt -o turtle data.nt
```

Or install them all on your `PATH`:

```sh
uv tool install rdflib-turbo
rdfpipe-turbo -i nt -o turtle data.nt
```

If the commands are not found, run `uv tool update-shell` and restart your
shell. Tool environments are isolated: the drop-in import redirect below applies
only inside that environment, so use `uv add` for Python imports in your project.

## Drop-in for `import rdflib`

Installing rdflib-turbo makes existing RDFLib code build native graphs without
edits. rdflib-turbo extends the real `rdflib` distribution (a dependency), so
`import rdflib` still loads RDFLib itself; only the two top-level classes
`rdflib.Graph` and `rdflib.Dataset` are served by rdflib-turbo:

```python
import rdflib
import rdflib_turbo

g = rdflib.Graph().parse(data="<urn:s> <urn:p> 1 .", format="turtle")
assert rdflib.__turbo__  # True only when rdflib-turbo serves the overlay
assert type(g) is rdflib_turbo.Graph
assert isinstance(rdflib.graph.Graph(), rdflib.Graph)  # rdflib's own graphs still check
```

A start-up hook in the wheel (`rdflib_turbo_alias.pth`, standard library only,
about 0.1 ms per interpreter start) executes the real `rdflib` package and then
rebinds `rdflib.Graph` and `rdflib.Dataset`. Every other name and every
`rdflib.<module>`, including `rdflib.graph.Graph`, `rdflib.ConjunctiveGraph`
and `rdflib.__version__`, stays RDFLib's. Type checks keep RDFLib's meaning, so
libraries that check `isinstance(x, rdflib.Graph)` keep accepting ordinary
graphs, and `class MyGraph(rdflib.Graph)` still derives from RDFLib's class. The
overlay serves every importer, including pySHACL, OWL-RL and other libraries
built on RDFLib.

Unsupported RDFLib APIs fail explicitly, never by silently falling back to
RDFLib's Python store: `rdflib.Graph(store=...)` with a plugin or custom store
raises `UnsupportedStoreError` (use `rdflib.graph.Graph(store=...)` for those),
and parser options or SPARQL features the native engine lacks raise
`NotImplementedError`, `TypeError` or `RuntimeError`. A format that nobody
registered raises RDFLib's `PluginException`. Turn the overlay off with:

```sh
RDFLIB_TURBO_ALIAS=0 python app.py   # this package only
TURBO_ALIAS=0 python app.py          # every turbo package's alias
```

`0`, `false`, `no` and `off` turn an alias off. RDFLib's own commands
(`rdfpipe`, `sparqlquery`, `csv2rdf`, `rdf2dot`, `rdfs2dot`,
`rdfgraphisomorphism`) follow the switch; `rdfpipe-turbo` and the other
`-turbo` commands always use rdflib-turbo. See
[ADR 0081](https://github.com/legra-ai/rdflib-turbo/blob/main/docs/adr/0081-rdflib-import-alias.md).

## RDF 1.2

Turtle, TriG, N-Triples and N-Quads parse RDF 1.2: triple terms
`<<( s p o )>>`, reifiers and annotations (`:s :p :o ~ :r {| :src :doc |}`),
`VERSION` / `@version`, and base-direction literals `"text"@ar--rtl`. They are
stored, queried with SPARQL 1.2 (`TRIPLE`, `SUBJECT`, `isTRIPLE`, ...) and
serialized natively. RDFLib 7 has no type for either term, so rdflib-turbo
returns its own typed RDFLib nodes:

```python
from rdflib import Literal, URIRef
from rdflib_turbo import BaseDirection, DirectionalLiteral, Graph, TripleTerm

g = Graph().parse(
    data="""
    PREFIX : <http://example.org/>
    :s :p :o ~ :r .
    :s :label "مرحبا"@ar--rtl .
""",
    format="turtle",
)
ex = "http://example.org/"
reifies = URIRef("http://www.w3.org/1999/02/22-rdf-syntax-ns#reifies")
assert g.value(URIRef(ex + "r"), reifies) == TripleTerm(
    URIRef(ex + "s"), URIRef(ex + "p"), URIRef(ex + "o")
)
label = g.value(URIRef(ex + "s"), URIRef(ex + "label"))
assert label == DirectionalLiteral("مرحبا", "ar", BaseDirection.RTL)
assert label != Literal("مرحبا", lang="ar")
```

`TripleTerm` is an `rdflib.term.Identifier` whose string is its N-Triples 1.2
form; `DirectionalLiteral` is an `rdflib.Literal` whose equality includes its
`direction` (its `datatype` is `None`, like RDFLib's language-tagged literals).
With the import alias on, RDF 1.2 data read through `import rdflib` yields these
classes; import them from `rdflib_turbo`, since the alias adds no names to
`rdflib`. Triple terms nest at most `MAX_TRIPLE_TERM_DEPTH` (32) levels in
parsing and conversion (`TripleTermNestingError`). A path that cannot carry an
RDF 1.2 term, such as a SHACL report record, raises `UnrepresentableTermError`
instead of dropping it. See
[ADR 0086](https://github.com/legra-ai/rdflib-turbo/blob/main/docs/adr/0086-rdf12-term-mapping.md).

`Graph.serialize` and `Dataset.serialize` write these terms, or raise
`UnrepresentableTermError` before they open the destination:

| Format | Base direction | Triple term |
|---|---|---|
| Turtle, longturtle, TriG, N3 | `"x"@en--ltr` | `<<( … )>>` |
| N-Triples, N-Quads, RDF Patch | `"x"@en--ltr` | `<<( … )>>` |
| RDF/XML (`xml`, `pretty-xml`) | `its:dir` | `rdf:parseType="Triple"` |
| JSON-LD | `@direction` | Error |
| HexTuples, TriX | Error | Error |
| Query results as JSON (`json`) | `its:dir` | `"type": "triple"` |
| Query results as XML (`xml`) | `its:dir` | `<triple>` |
| Query results as CSV (`csv`) | Left out, like the language | As text |

RDF/XML with such a term has `rdf:version="1.2"` on its first element. Its layout and your
prefixes stay the same. `Store.serialize` writes both terms too, except that JSON-LD
raises `ValueError` for a triple term. If another thread adds the first such term while
RDF/XML, JSON-LD, HexTuples or TriX is being written, that raises an error as well, and the
destination is then incomplete.

`first_rdf12_terms()` of a `Graph` or `Dataset` tells whether it has such terms, before you give
the data to a program that doesn't know them. It returns the first literal with a direction and
the first triple term as text, such as `('"x"@en--ltr', None)`, and `(None, None)` for data
without them. A `Dataset` searches all its graphs, a `Graph` only itself. It doesn't look inside
N3 formulas.

The results of our graphs, datasets and stores are `rdflib_turbo.Result` objects, a subclass of
RDFLib's `Result`. Read a document with `rdflib_turbo.Result.parse` to get these terms back:
`rdflib.query.Result.parse` is still RDFLib's, and leaves out directions. RDFLib's own results
and its registered formats don't change, and a format that you registered yourself is used here
too. CSV leaves out languages and directions by its standard.

As XML, results of RDFLib have an empty literal for the numbers `0` and `0.0`, for `false` and
for a duration of zero, and `"\r"` comes back as `"\n"`. Ours have the value, and write `"\r"` as
`&#13;`.

If a JSON-LD `context` gives strings a direction with `@direction`, a string that has a language
but no direction is written in full, so that it gets none.

As RDF/XML 1.2 requires, reading ignores `its:dir` and properties with
`rdf:parseType="Triple"` where `rdf:version="1.2"` is missing: such a literal keeps its
language only, and such a statement is left out. A warning in the log says so, and also
names the direction of a literal without a language.

JSON-LD keeps `@direction` for a string that has a language. The log warns of the direction of
one without. RDFLib's parser still reads a document whose `@context` is an address, and loads it,
but directions, errors and warnings are the same as for a context in the document itself. The
one difference: repeated members aren't reported if you give parser options such as `context`.

## RDFLib Graph and dataset facades

`rdflib_turbo.Graph` and `rdflib_turbo.Dataset` are the native classes; with
the alias on, `rdflib.Graph()` and `rdflib.Dataset()` build them too.

| API | Data owner and intended use |
|---|---|
| Dataset | RDFLib Dataset facade over one native Store, with inference/SHACL adapters |
| Store | Native memory or persistent storage, SPARQL Update and scoped transactions |
| Graph | RDFLib Graph facade over one native Store graph |
| StoreDataset | Another name for the same Dataset class |

```python
from rdflib import Literal, URIRef
from rdflib_turbo import Graph, StoreDataset

alice, name = URIRef("urn:alice"), URIRef("urn:name")
graph = Graph()
graph.add((alice, name, Literal("Alice")))
assert list(graph.objects(alice, name)) == [Literal("Alice")]
assert graph.query('ASK { <urn:alice> <urn:name> "Alice" }').askAnswer

dataset = StoreDataset()
dataset.default_graph.add((alice, name, Literal("default")))
named = dataset.graph(URIRef("urn:people"))
with dataset.transaction() as pending:
    pending.graph(URIRef("urn:people")).add((alice, name, Literal("Alice")))
    assert len(named) == 0  # Other views see committed state
assert list(named.objects(alice, name)) == [Literal("Alice")]
```

These facades reuse RDFLib terms, namespace management, serializers and graph
utility algorithms. Statements, pattern matching, counts and SPARQL remain in
native storage; no reference Memory graph or Python SPARQL evaluator runs.
Committed Graph and Dataset iteration reads bounded native batches. Union
statements and their lazy context iterators share one pinned snapshot. Explicit
transaction iteration retains its pending-state reader; query results and
serialization can still materialize larger results.

StoreDataset graph views share their native backend and namespace bindings.
Queries use the default graph unless StoreDataset(default_union=True) is selected;
a named Graph query uses its own graph as the query's default graph. Dataset-level
queries can address named graphs with GRAPH. Graph(store=store, identifier=...)
and StoreDataset(store=store) also accept an existing native Store, including a
persistent Store. Namespace bindings are facade metadata and are not persisted.

Use Graph.transaction() or StoreDataset.transaction() as a context manager.
Pending views see the same transaction's writes; normal exit commits statements
and namespace changes together, while exceptions abort them. Native operation
failures abort even when caught inside the scope. Nested transactions and manual
commit()/rollback() on the RDFLib adapter are unsupported. Parsing is atomic and
uses RDFLib input-source handling followed by the native parser, or by the parser
registered with RDFLib for other formats. JSON-LD accepts
`version` and `base`; ordinary string/file input in the default 1.1 mode uses
the native parser. Input sources exposing JSON-LD HTTP context-link metadata
execute the selected RDFLib plugin so that metadata is preserved.
Without a base in the document, names such as `<#a>` are resolved as in RDFLib: against
`publicID`, else the address or path of the document, else the current folder. The `base` of a
graph is for writing only, except for RDF/XML without any other base. `Store.parse` doesn't use the current folder: there a relative name
without `publicID` is an error. **In JSON-LD, `Store.parse` drops every statement with such a
name, without a message**, as the JSON-LD standard says and pyoxigraph does: give `publicID`.
If the current folder was removed, RDFLib reads nothing. Here a document without relative names
can be read, except JSON-LD in which a word such as `"name"` could be one: `FileNotFoundError`.
SPARQL without `BASE` keeps relative names as they are.
For N-Triples and N-Quads, `bnode_context` and `skolemize` select RDFLib's parser. The dictionary
is used and filled as in RDFLib, also if the document has an error later. The graph then
stays as it was, as with every format.
Options such as `context`, `skolemize`, `encoding`, `extract_all_scripts`, and
version 1.0 execute the selected RDFLib JSON-LD parser directly into the same
native transaction. Plugin errors abort its writes and namespace changes.
Unknown options, unsupported versions, generalized RDF output, and keyword
options for other native formats raise explicit errors. Plugin parsing has its own
Python execution cost. JSON-LD preserves explicitly supplied blank-node IDs;
generated IDs remain fresh. Other document syntaxes, including Turtle, scope
blank-node labels to each parse operation.

Parsing binds the prefixes that a document declares, as RDFLib does. For RDF/XML
this includes a prefix that later elements declare for another namespace: `ex`
then also gives `ex1`. One difference remains: for `xmlns=""` RDFLib binds a
made-up prefix, `default1`, to an empty namespace, and rdflib-turbo binds nothing.

SPARQL uses the native processor. Queries accept strings or prepared RDFLib
queries; updates require strings. Both accept RDFLib `initBindings`,
including variables hidden by nested projections. Parameter terms remain native;
they are never inserted into query text. Graph.update() uses that graph for
unqualified reads and writes, including graphs identified by blank nodes, and
retains the enclosing transaction. Use StoreDataset.update() for dataset updates,
including explicit GRAPH clauses. Alternate processors, prepared updates, quoted
graphs and arbitrary RDFLib store plugins are unsupported. See the
[facade decision](docs/adr/0009-native-rdflib-graph-facade.md),
[scoped UPDATE contract](docs/adr/0051-scoped-native-graph-update.md) and
[bounded read contract](docs/adr/0011-bounded-typed-scoped-reads.md).

### Functions of your own in SPARQL

Functions that you register with RDFLib's `register_custom_function` or `custom_function` are
called in queries, updates, prepared queries and SHACL shapes, on the thread of the caller:

```python
from rdflib import Literal, URIRef
from rdflib.plugins.sparql.operators import register_custom_function
from rdflib_turbo import Graph

register_custom_function(URIRef("urn:f:twice"), lambda value: Literal(int(value) * 2))

graph = Graph().parse(data="<urn:a> <urn:p> 1, 2 .", format="turtle")
rows = graph.query("SELECT ?v { ?s <urn:p> ?v FILTER(<urn:f:twice>(?v) > 2) }")
[row.v.toPython() for row in rows]  # [2]
```

These points differ from RDFLib:

- **Return an RDF term, such as `Literal(...)`.** `BIND(:f(?v) AS ?t)` with a function that returns
  the Python value `2` gives `2` in the row in RDFLib. Here it gives `Literal(2)`:
  `row.t.toPython() == 2` holds, `row.t == 2` doesn't. A `RegisteredFunctionWarning` names the
  function once. `None` still means no value.
- An argument with an error, such as `1/0`, makes the call an error, as in SPARQL 1.1 (section 17.2).
  RDFLib passes the exception to the function.
- A boolean or number with an invalid text, such as `"True"^^xsd:boolean`, is false in a condition
  (section 17.2.2), so `FILTER(:f(?v))` leaves out the row, as `FILTER(?v)` does. RDFLib takes it for
  true. The term itself never changes: a function that returns its argument gives back that very term.
- A function without arguments, `:f()`, is called. In RDFLib 7.6.0 that is always an error.
- An exception comes from `query()` itself, not while you read the rows. A [prepared
  query](#prepared-queries) with a function is evaluated as you read, so there it comes later, as in
  RDFLib. An update with such an exception changes nothing; RDFLib keeps the operations before it.
  In an explicit transaction it ends the transaction, without changes.
- A `KeyError` in a function always reaches you. RDFLib loses it if the call is part of another
  expression: `STR(:f(1))` then gives `"None"`.
- In an update a function can read the graph, as it was before the update, but not change it. A
  function can't use the transaction that calls it. Both give a `RuntimeError`.
  A function that starts a thread and waits for it, while that thread uses this transaction, waits
  forever.
- How often and in which order a function is called isn't fixed. A call that can't change the result,
  as in `FILTER(:f(?v) || true)`, may be left out.

As in RDFLib, a `SPARQLError` or `TypeError` in a function is an error in the expression, so `BIND`
gives no value and `FILTER` leaves the row out. Any other exception stops the query and reaches you.
A function that isn't registered is also an error in the expression, without a message.

A statement that calls a function registered with `raw=True` is evaluated by RDFLib's own engine,
because the function needs its expressions. So is every statement while `CUSTOM_EVALS` has an
entry, which installed packages can add too. This is slower, the rows are RDFLib's, and exceptions
of a query can come while you read them. `SERVICE` raises `NotImplementedError` there, before
anything is asked. The low-level `Store` raises
`NotImplementedError` for a `raw=True` function and doesn't use `CUSTOM_EVALS`.

**In SHACL shapes**, all SPARQL calls these functions: constraints, validators, targets, rules and the
functions that the shapes graph declares. The rules above hold there too. Compiled shapes see each
later change of the registration.

- A function that the shapes graph declares itself (`sh:SPARQLFunction`, with `advanced=True`) comes
  first. pySHACL then also removes yours from RDFLib; here it stays.
- An exception comes out of `validate()`, and rules then change nothing. pySHACL loses a `KeyError` in
  some validators.
- `sh:expression` can't name such a function, as in pySHACL. It can call a declared function that
  calls yours.
- A shape that calls a function registered with `raw=True` gives a `NotImplementedError`.
- `CUSTOM_EVALS` has no effect on shapes.
- A function that doesn't exist gives an `UnknownFunctionWarning` with its name, once. pySHACL says
  nothing. In both, the call is an error in the expression, so a `FILTER` with it finds nothing.
- `ShapesGraph.add_shacl_function` makes a function known to `sh:expression` and rules, and not to
  SPARQL, as in pySHACL. For SPARQL, register it with RDFLib.

### Prepared queries

The native engine runs a query from `prepareQuery` if it has only graph patterns, `OPTIONAL`,
`UNION`, `MINUS`, `EXISTS`, `VALUES`, `ORDER BY`, `LIMIT`, comparisons and `&&`, `||`, `!`.
**All other prepared queries run in RDFLib's Python evaluator on our graph, at about RDFLib's
speed.** That is the case for paths, functions such as `STR` and `REGEX`, `IN`, arithmetic,
`COUNT` and other aggregates, `GROUP BY`, registered functions, and `CONSTRUCT WHERE`.
Pass the query as text to run it natively:

| At RDFLib's speed | Native |
|---|---|
| `graph.query(prepareQuery("SELECT (COUNT(*) AS ?n) { ?s ?p ?o }"))` | `graph.query("SELECT (COUNT(*) AS ?n) { ?s ?p ?o }")` |

Such a prepared query gives RDFLib's results, except that [functions of your
own](#functions-of-your-own-in-sparql) have the same rules as in text. Threads can share a prepared query on our graph
classes. RDFLib's own `Graph`, `Dataset` and `ConjunctiveGraph` on our store evaluate such a query
themselves, and can then lose rows or mix up values, as in RDFLib. Give each thread its own
prepared query there.

These are the main other cases in which RDFLib's results differ from the native ones:

| Query | Native | In RDFLib's evaluator |
|---|---|---|
| Comparison of different types, such as `?v > false` for a number | An error, so no value | An order of the types, so `true` or `false` |
| `CONSTRUCT` with a literal as subject | Leaves the statement out | Adds the statement |
| `SUM` with a value that is not a number | No value | Raises an exception |
| `GRAPH` on a `Graph`, not a `Dataset` | No row | Raises an exception |
| `GROUP BY` when nothing matches | No row | One empty row, which a loop skips |
| `ORDER BY` an expression with an error in several rows, such as `ABS(?v)` for texts | Those rows come first | Raises a `TypeError` |
| `ORDER BY` equal texts with different language tags | Without regard to the case of the tag: `@de` before `@Fr`. SPARQL leaves this order open | By the text of the tag, so capitals come first: `@Fr` before `@de` |
| A condition on a boolean with an invalid text, such as `"True"^^xsd:boolean` | False | True |
| `sameTerm` of an expression with an error, such as `1/0` | No value | False |
| `COUNT(DISTINCT ?x)` with `VALUES ?x { 1 01 1.0 }` | 3 | 2: RDFLib's parser reads `01` as `1` |

Without `ORDER BY`, a `SELECT` in RDFLib's evaluator finds its rows while you read them. If its
transaction has closed by then, reading them raises an error.

While `CUSTOM_EVALS` has an entry, every prepared query runs in RDFLib's evaluator. A prepared
query with `SERVICE` always runs natively, from its text. If you changed its algebra, that raises
`NotImplementedError`: change the text and prepare it again. `FROM` chooses graphs of the dataset and opens no address. Prepared
updates raise `TypeError`: pass the text. See [ADR 0046](docs/adr/0046-owned-prepared-query-algebra.md).

### Pickling and deep copies

`pickle` and `copy.deepcopy` work for a `Graph`, `Dataset` and `Store` in memory, also with
`multiprocessing`. They keep what RDFLib keeps: statements, names of blank nodes, prefixes and
empty graphs. They also keep what RDFLib loses: the `base`, which graph is the `default_graph` of a
`Dataset`, and the spelling of literals such as `"01"^^xsd:integer`. Only in a graph with N3
formulas or variables does `"01"` become `"1"`, as in RDFLib, whose `Memory` holds it. See
[ADR 0099](docs/adr/0099-pickle-graphs-in-a-form-of-our-own.md).

- **A named graph takes its whole store along**, as in RDFLib. To send only that graph, send
  `graph.copy()`.
- A subclass of `Graph` comes back as `Graph`, without its own attributes, as in RDFLib.
- A graph inside an open transaction and a store on disk raise `TypeError`. `graph.copy()` gives a
  copy in memory, which can be pickled.
- A pickle can be read on any platform, and by each version that knows its format. For files that
  you keep for long, N-Quads is the better choice.
- Python can run code from a pickle: load only those from sources that you trust. Our part of a
  pickle has a hash, so damage in it is an error. Python's own part around it has none.

### N3 formulas and variables

A graph that gets its first N3 formula (a `QuotedGraph`) or `Variable`, from a document
or from `add`, moves to RDFLib's own `Memory` store, together with all graphs that share
its store. `graph.store`, identifiers, namespaces and statements stay. From then on:

- Results are RDFLib's: queries, set operations, all writers, copies and pickling.
- SPARQL updates change what they change in every other graph, and not what RDFLib changes.
  RDFLib loses statements when an update inserts what it also deletes, for example to swap
  two values. In a `Dataset` it also empties named graphs for `CLEAR DEFAULT`, ignores
  `WITH`, and accepts literals as subjects.
- `LOAD` and `SERVICE` work as in every other graph (see
  [Queries and updates from others](#queries-and-updates-from-others)). An endpoint never
  gets a formula or a variable. `SERVICE` first copies the statements, and if another thread
  changes the graph while an endpoint answers, it asks again, at most five times.
- Different from RDFLib: `FROM` and `USING` never open an address. They choose graphs of the
  `Dataset`, as in every other `Dataset`, and a graph that it does not have is empty.
- **The graph is slower from then on, also after the formula is removed.** It has the speed
  of RDFLib. Other graphs keep theirs. To get the speed back, copy what you need into a new
  graph. When no formula or variable is left, that is `graph.copy()` for a `Graph` and
  `Dataset().addN(dataset.quads())` for a `Dataset`.
- What RDFLib does not have raises `NotImplementedError` with a clear message: transactions,
  `infer`, `canonicalize`, SHACL rules with pyshacl-turbo and closures with owlrl-turbo. So
  do the methods of a `Store` that has moved, and formulas in a persistent `Store`.
- pyshacl-turbo validates the facts, of a graph or of an N3 text. Each formula and variable
  is a blank node there, and the statements inside formulas are no facts. In a `Dataset` with
  pre-inference pySHACL does count them, and reports violations that are not there.
- TriX, HexTuples, RDF Patch and your own registered parsers read into the graph itself, so
  a patch also deletes from it. An error undoes all they changed. Formulas that such a parser
  adds need a graph that has moved before: otherwise they raise `NotImplementedError`.
- While a graph moves, a write from another thread raises `RuntimeError`, as it does during
  a transaction.

Use N3 to write such a graph. As in RDFLib, Turtle, TriG and N-Triples output then holds
names in braces that no parser reads, JSON-LD has `null`, HexTuples leaves the statements
out, and RDF/XML raises.

Other differences from RDFLib:

- Numbers keep their spelling: `1e3`, where RDFLib makes `1000.0`.
- Names that N3 forbids are written as full IRIs, inside formulas too.
- `[ = :x ]` gives an `owl:sameAs` statement. RDFLib uses `:x` in place of the node.
- `INSERT DATA`, `CLEAR`, `DROP`, `ADD`, `COPY` and `MOVE` with the default graph of a moved
  `Dataset` change that graph. RDFLib raises, or empties the other graphs too.
- These raise `ValueError`, where RDFLib reads them: a bare `_:`, `@forAll ?x`, an unknown
  escape such as `\v` in a string, four quotes at the end of a string in three quotes,
  a name after the colon in `@prefix a:b`, IRIs with spaces or line breaks, formulas in
  triple terms, and `rdf:langString` or `rdf:dirLangString` as a datatype without a
  language tag.

N3 rules are read and written, not run.

### Canonical forms and isomorphism

`Graph.canonicalize()` and `Dataset.canonicalize()` return W3C RDFC-1.0
canonical N-Quads (`hash_algorithm=HashAlgorithm.SHA256` by default, or
`SHA384`) with the stored lexical forms. `rdflib_turbo.compare` mirrors
`rdflib.compare`: `isomorphic`, `to_canonical_graph` and `graph_diff` run
natively; `IsomorphicGraph`, `to_isomorphic` and `similar` are RDFLib's own.
With the alias on, `rdflib.compare` runs RDFLib's own algorithm, and ignores the
case of language tags if one of the graphs is native. See ADR 0080 and ADR 0081.

Intentional differences from RDFLib:

| Behaviour | RDFLib 7.6 | rdflib-turbo |
| --- | --- | --- |
| Lexical forms of parsed typed literals | Normalized by default: `"2020-04-22T17:56:44Z"^^xsd:dateTime` becomes `"2020-04-22T17:56:44+00:00"` | Kept as written in the document, including when read back, queried and serialized. Two spellings of one value are two RDF terms, so compare values (`literal.value`, SPARQL `=`) rather than terms when matching against graphs parsed by plain RDFLib |
| `Graph.isomorphic(other)` | Heuristic: compares sizes and ground triples only, so it can return `True` for graphs that differ in blank-node structure | Exact, the same answer as `rdflib_turbo.compare.isomorphic`. With the alias on, `rdflib.compare.isomorphic` gives it too |
| Canonical blank-node labels (`to_canonical_graph`, `graph_diff`) | `cb<hash>` from RGDA1 | RDFC-1.0 `c14n0`, `c14n1`, ...; equally deterministic, not equal to RDFLib's labels; `stats` holds only `triple_count` |
| JSON-LD with a `@base` that is no IRI, such as `http://e.org/{x}/` | Uses it | Raises `ValueError`, because relative IRIs would have no base |
| `<x/y>` in Turtle or TriG against a base with dot segments, such as `http://e.org/a/../b` | `http://e.org/a/../x/y` | `http://e.org/x/y`, as RFC 3986 says and RDFLib reads it in RDF/XML |
| An RDF/XML entity that contains markup, refers to itself, or could only be declared in an external DTD | Reads the document; leaves out an entity it does not know | Raises `ValueError`. Nothing external is ever fetched |
| Text of an XML literal in RDF/XML (`rdf:parseType="Literal"`) | Leaves out the namespace of a prefix that only attributes use, or when another prefix already stands for that namespace, so the text may be no valid XML. Keeps the order of attributes, and may give an element another prefix of its namespace | Exclusive canonical XML: declares every prefix that elements and attributes use, sorts attributes, and keeps the prefix of each element. Otherwise the parsers give the same text, which RDFLib then normalizes by default, for example `<b></b>` to `<b/>` |
| JSON-LD value of type `rdf:langString` or `rdf:dirLangString` without a language | Keeps it, as pyoxigraph does | Raises `ValueError`, as for every other format: RDF 1.2 has no such literal |
| JSON-LD that expands far beyond its own size, such as a `@vocab` of 500 KB with 400 names | Reads it, with as much memory as that takes | Raises `ValueError` and leaves the graph unchanged |
| Turtle, TriG and N3 names that the grammar forbids, such as `e:µm`, a prefix `1`, or a namespace cut inside `%E6` | Written, and refused by other readers | Written as full IRIs |
| Equal literals whose language tags differ only in case, such as `"x"@en-GB` and `"x"@en-gb`, in several triples | A search by predicate shows one spelling for all of them | Each triple shows its own spelling. Both compare language tags without regard to case |
| Graphs that differ only in the case of a language tag, in `isomorphic` and `graph_diff` | `rdflib.compare` says different, although `Graph.isomorphic` says they are the same. If one graph has a tag in two spellings, it can even call an exact copy different | The same, if at least one of the graphs is native: in `rdflib_turbo.compare`, in `Graph.isomorphic`, and with the alias on in `rdflib.compare`. The graphs that `graph_diff` and `to_canonical_graph` return keep the tags as written; `graph_digest()` of a native graph is computed from tags in lower case, so it can differ from the digest that RDFLib gives the same graph. With the alias off, `rdflib.compare` answers as RDFLib does, and so do `similar` and `to_isomorphic` of `rdflib_turbo.compare` |
| A language tag of more than 56 characters | Kept | Letters after the 56th come back in lower case |
| A number or boolean in Turtle, TriG or N3 whose text has no short form with the same meaning, such as `"1"^^xsd:boolean`, `"1."^^xsd:decimal` or `" 1"^^xsd:integer` | Written without quotes, and then an integer, other text or an error when it is read | Written in quotes with its datatype. `"1"^^xsd:decimal` is `1.0` and `"1"^^xsd:double` is `1e+00`, as in RDFLib |
| A string of several lines in Turtle, TriG or N3 that ends with `\"` | Written with that quote unescaped, which Turtle does not allow. RDFLib reads it, other parsers do not | Written with the last quote escaped |
| A list in Turtle or N3 below a blank node that is used twice, a list that shares cells, has no end or runs in a circle | Can be written twice in part, loses a statement or never finishes, depending on the names of the blank nodes | Written once and completely |
| JSON-LD with a list that several nodes mention, or that is circular | The list is written again for each of them, or its statements are lost | Such a list is written as `rdf:first` and `rdf:rest` nodes; `@list` only if that says everything |
| JSON-LD or `pretty-xml` with blank nodes that only mention each other | Left out | Written |
| JSON-LD context with a `@container: @list` term, for several lists, no list, or items of another type | Lists are joined, `TypeError`, or items are lost | The term is used only if it fits |
| JSON-LD of a `Dataset` with named graphs, whose default graph has several nodes | An object with only `@graph` beside the others, which means a graph without a name | The nodes themselves. A document with only the default graph is the same as RDFLib's |
| `pretty-xml` with a blank node that is used twice more than `max_depth` levels deep | Its statements are lost | Written |
| `pretty-xml` with literals, or an item written before, in a list | `parseType="Collection"`, which no longer has them, or `ValueError` when it is read | Ordinary `rdf:first` and `rdf:rest`, or a reference to the item |
| JSON-LD values `INF`, `-INF` and `NaN` of `xsd:double` | The words `Infinity` and `NaN`, which are no JSON | Text with its datatype |
| JSON-LD with a context: text that is no number or boolean, such as `"x"^^xsd:double` | A plain string | Text with its datatype |
| RDF/XML predicates and types that XML does not allow as a name, such as `e:µm` or `e:a%20b` | Written, and refused by every XML parser | Split later, as in `p1:m`, or `ValueError` with nothing written if that is impossible |
| SPARQL `<`, `<=`, `>` and `>=` for an `xsd:dateTime` with and one without a time zone | The one without a zone is always smaller, so `"2021-01-01T00:00:00"^^xsd:dateTime < "2020-01-01T00:00:00Z"^^xsd:dateTime` is true | That example is false. If the answer depends on the missing zone, because the two are less than 14 hours apart, the comparison is an error |
| SPARQL `AVG` over values that are not all numbers, such as 1, `"a"` and 3 | The average of the numbers: 2 | No value, as the W3C tests want. A missing value, as with `OPTIONAL`, is left out in both |
| SPARQL `GROUP_CONCAT` or `COUNT` of an expression with an error, such as `1/?x` for 0 | Joins the message `divide by 0`, or counts the error | `GROUP_CONCAT` gives no value, `COUNT` leaves the error out |
| SPARQL `&&` with an error before a false, as in `FILTER(!(1/0 && false))` | An error, so no row | True, because an error and false make false (SPARQL 1.1, section 17.2). `false && 1/0` is false in both |
| SPARQL `IN` and `NOT IN` with an error in the list, as in `FILTER(5 NOT IN (1/0))` | The error counts as another value, so true | An error, so no row, if no other member is equal (sections 17.4.1.9 and 17.4.1.10) |
| SPARQL `EXISTS` that is only a subquery, inside another `EXISTS`: `FILTER EXISTS { FILTER EXISTS { SELECT ?x { ?x :p :absent } } }` | Loses the subquery, so the inner `EXISTS` is always true and `NOT EXISTS` always false | Runs the subquery, so false here. With double braces, `EXISTS { { SELECT ... } }`, both are the same |
| SPARQL `GROUP BY` of a variable without a value, in a subquery beside other patterns: `?s :p ?n { { SELECT ?n { } GROUP BY ?n } ?y a :C }` | Gives `?n` Python's `None`, which fits no value, so no row | Leaves `?n` without a value, which fits every value (section 18.3), so the row stays |
| SPARQL `EXISTS` or `NOT EXISTS` in braces, with a variable from before the braces: `?x :s ?k . ?y :q ?k . { ?z :q ?k . FILTER EXISTS { ?w :t ?y } }` | A query looks for a `?w` with the `?y` of the row outside. An update evaluates the braces on their own | A `Store` and SHACL evaluate the braces on their own (SPARQL 1.1, section 18.5): `?y` has no value there, so any `?w` will do. pySHACL does as RDFLib's queries. `query` of a `Graph` or `Dataset` does too, and so does `update`, which can then change too much. Put the `EXISTS` outside the braces if it must see `?y` |
| A condition in a subquery in `EXISTS` with a variable from outside: `?s :p ?o FILTER EXISTS { SELECT ?x { ?x :q ?o FILTER(?o = 1) } }` | The pattern sees the value of `?o`, the condition does not, so no row | The same for `query` and `update` of a `Graph` or `Dataset`. In a `Store` the condition sees the value too (SPARQL 1.1, section 18.6), so the rows in which `?o` is 1. In SHACL it only sees the value if the subquery returns `?o`; pySHACL never does |
| An `EXISTS` in such a subquery, if the pattern before it gives no value to a variable of the subquery itself: `?s :p ?o . ?s :q ?m FILTER EXISTS { SELECT ?o { ?s :p ?o FILTER EXISTS { ?x :r ?m } } }` | The inner `EXISTS` sees the value of `?m`. With a variable of its own in the pattern, as in `?s :p ?v`, it does not | The inner `EXISTS` never sees it in a `query` or `update` of a `Graph` or `Dataset`, so an `update` can then change too much. Write its pattern in the subquery itself, `?s :p ?o . ?x :r ?m`: that sees the value everywhere. SHACL does as RDFLib and pySHACL. A `Store` always sees it (SPARQL 1.1, section 18.6) |
| Such a condition in an `EXISTS` that is all there is in another `EXISTS`: `?s :p ?o FILTER NOT EXISTS { FILTER EXISTS { SELECT ?x { ?x :q ?o FILTER(?o = 1) } } }` | No row, because the inner `EXISTS` is always true. pySHACL does the same | A `Store` answers as SPARQL 1.1. `Graph`, `Dataset` and SHACL run the subquery, but its condition has no value for `?o`, so every row |
| `MINUS` in a subquery in `EXISTS` that returns a variable from outside, if its two sides share no variable: `?s :p ?o FILTER EXISTS { SELECT ?x ?o { ?x :q ?y MINUS { ?v :r ?w } } }` | Counts the outer values as shared, so `MINUS` removes every row, also if `?o` is not returned | The same if `?o` is returned, also in a `Store` and SHACL. By SPARQL 1.1 (sections 8.3 and 18.6) `MINUS` removes nothing here. Leave `?o` out of the `SELECT` if the pattern doesn't need it |
| A count of equal rows from a group inside a subquery in `EXISTS`: `EXISTS { SELECT ?x { ?x :q ?s { SELECT ?x { ?x :q ?z } } } GROUP BY ?x HAVING(COUNT(*) > 1) }` | Counts equal rows of the inner group once | The same for `query` and `update` of a `Graph` or `Dataset`. A `Store` and SHACL count each row (SPARQL 1.1, section 18.5) |
| SPARQL `MIN` and `MAX` of IRIs | A string with the text of the IRI | The IRI |
| SPARQL `GROUP BY` without a match, as in `SELECT ?x { ?x :p :absent } GROUP BY ?x` | One empty row | No row, as the W3C tests want |
| SPARQL `STRDT` of a number, date, IRI or text with a language, and `STRLANG("a", "")` | A literal | No value, as the W3C tests want |
| SPARQL paths of length zero from a term that is not in the graph, if the term comes from `VALUES` or `BIND` or the path has a second open end: `VALUES ?s { :absent } ?s :p* ?z`, or `:absent :p?/:q? ?z` | One row, with `:absent` for `?z` | No row. There such a path starts at a variable, and SPARQL 1.1 section 18.4 then takes only the nodes of the graph. So `FILTER NOT EXISTS` with it is true, and a `DELETE` with that filter deletes. `:absent :p* ?z` gives `:absent` in both |
| Pathological ("poison") inputs | Runs without a limit | Raises `CanonicalizationBudgetExceeded` (a `RuntimeError`) once `work_budget` (default 1,000,000 units) is spent; pass a larger budget to continue |
| `DELETE WHERE { ... }`, `DELETE DATA { ... }` and `CLEAR DEFAULT` on a `Dataset`, without `GRAPH` | Also delete from the named graphs, with and without `default_union` | Delete only from the default graph, as SPARQL says. To delete a statement everywhere, run `DELETE { GRAPH ?g { ... } } WHERE { GRAPH ?g { ... } } ; DELETE WHERE { ... }`, and `CLEAR ALL` to empty all graphs |
| `ADD`, `COPY` and `MOVE DEFAULT TO <graph>` on a `Dataset` | Raise `ValueError`; `COPY` and `MOVE` empty the target first | Copy or move the statements of the default graph itself, also with `default_union` |
| `LOAD <address>` in an update | Keeps the statements before an error, also with `SILENT`. After an RDF/XML document it keeps statements of its attempt to read it as Turtle | Reads the same formats, addresses and files, and adds the whole document or nothing. An error undoes the whole update |
| **A query in which a nested group gives a variable another value**, as in `SELECT * { ?s :p ?x { BIND(:zz AS ?s) } }`, or with `GRAPH ?g { ?s ?p ?o } { BIND(:g1 AS ?g) }` | Returns all rows, also those with another value; an update with such a `WHERE` leaves them out | Leaves out the rows with another value, as SPARQL 1.1 says (section 18.5): the first example gives no rows, the second only those of `:g1`. Updates do the same. **Not yet if the group uses a variable from outside its braces**, as in `?y :p ?x { BIND(COALESCE(?y, :zz) AS ?x) }`: then all rows stay, and an update can change too much |
| A path in a named graph that does not exist: `GRAPH :nowhere { :absent :p* ?z }` | One row, with `:absent` for `?z`. So `FILTER NOT EXISTS` with it is false | No row, by SPARQL 1.1 section 18.6. So `FILTER NOT EXISTS` with it is true, and a `DELETE` with that filter deletes |
| **An update with such a group inside `OPTIONAL`**, as in `?y :p ?x OPTIONAL { ?y :p ?x { ?y :q ?w BIND(?y AS ?x) } BIND(1 AS ?hit) } FILTER(!BOUND(?hit))` | Loses the value of `?y` in the `BIND`, so the group always matches and nothing changes | Matches only where `?x` is `?y`, as SPARQL 1.1 says, so the other statements change |
| `SERVICE <endpoint> { ... }` | Asks the endpoint once for each row found before it, and joins on the variables of that row only. With `SILENT`, a prefixed name or a variable as the endpoint, it asks nothing and gives no rows | Asks once for every 100 different rows and joins on all shared variables, as SPARQL says. Prefixed names work. `SILENT` asks too, and keeps the rows without the endpoint's data if that fails, with a warning in the log. Rows with a blank node among the shared values can't match anything there. They are never asked for, and don't stay, not even if the endpoint of a `SERVICE SILENT` is down. A variable raises `NotImplementedError`, also with `SILENT` |
| `MINUS` with a `SERVICE` inside an `OPTIONAL`, as in `?s :q ?n OPTIONAL { ?i :q ?j MINUS { ?s :q ?k SERVICE <endpoint> { ... } } }` | `MINUS` also compares `?s`, a variable from outside that its left side doesn't use. So here it removes every row of the `OPTIONAL` | Compares only variables that both sides use, as SPARQL 1.1 says (section 18.5). So here it removes nothing. Without a `SERVICE`, or another part that can give its own values, both do as RDFLib |
| `VALUES` straight before an `OPTIONAL` with a `SERVICE`, as in `VALUES ?s { :z } OPTIONAL { SERVICE <endpoint> { ?s :p ?o } }`, if the endpoint only knows others than `:z` | Loses the row of `:z`, because it forgets `?s` when it checks whether the `OPTIONAL` gave something | Asks about `:z` only, gets nothing and keeps the row, as SPARQL says. If the endpoint knows one of several values, the rows of the others are lost, as in RDFLib |
| `SERVICE` in an update | Asks when the operation runs, inside the update | Asks before the update begins. Raises `NotImplementedError` if the rows for the endpoint depend on an earlier operation of the same update |
| `SERVICE` with an answer that isn't SPARQL results in JSON, such as XML | Asks for JSON. Raises the error of Python's JSON reader, for example `JSONDecodeError`, without the address | Asks for JSON. Raises `ServiceError`, a `RuntimeError`, that names the endpoint and the `Content-Type` of the answer |
| Datasets passed to `isomorphic` | Fails on 4-tuples | Compared quad by quad, including graph names |
| A relative name such as `<#a>` in RDF/XML without a base: text, bytes and streams without `publicID` or `xml:base` | Keeps the name as it is written | Uses the `base` of the `Graph` if it is absolute, and otherwise raises `ValueError`. Give a `publicID`. A file given by its path is its own base in both |
| The same with a relative `publicID`, such as `"rel/x"` | Puts it before the name: `rel/x#a` | Raises `ValueError`, also if the `Graph` has a `base`. Without relative names, or with an absolute `xml:base`, the document is read |
| A name that is only a query, such as `<?q=1>`, in Turtle, N3 and TriG against `http://h/d/e` | Drops the file name: `http://h/d/?q=1` | Keeps it: `http://h/d/e?q=1`, as RFC 3986 says |
| Relative names in a file that you open yourself, `parse(open("my file.ttl"))` | The base keeps a space, which is no IRI, and JSON-LD then loses statements. For RDF/XML the base is the name of the file as you gave it | The base is the full, escaped path, as in `parse("my file.ttl")`. For RDF/XML the `base` of the `Graph` is used, and without one it's an error |
| `BASE <http://e/a/> BASE <b/>` in one query | The second replaces the first: `b/` | The second is resolved against the first: `http://e/a/b/`, as SPARQL says. A query of RDFLib's `prepareQuery` has `b/` |
| `FROM` and `USING` with a relative name | Opens a file of that name | Selects the graph of that name, and opens nothing |
| Turtle and TriG that the grammars forbid: `@prefix`, `@base`, `PREFIX` or `BASE` inside `{ }` of TriG; a literal as subject; a literal, blank node or list as predicate; the N3 paths `:a!:p` and `:a^:p`; `@a`; a `;` directly after the subject; `[] .` or `(1 2) .` as a whole statement; `<g> = { }`; `\uD800`; names such as `e:µm` | Reads some or all of them | Raises `ValueError`, as the W3C tests want |
| A relative path against a base without a path, as in `@base <urn:x> . <y> ...` | Refused in Turtle; RDF/XML keeps `y` | Raises `ValueError` in both |
| An RDF/XML language tag that repeats a variant, as in `sl-rozaj-rozaj` | Read | Raises `ValueError`: the tag is not valid |
| U+E01EF or U+EFFFF in a Turtle, TriG or N3 name | Read | Raises `ValueError`, because RFC 3987 does not allow it in an IRI |

`BNODE("b1")` in a query or update makes a node that exists nowhere else, as in RDFLib, also for
a `Store`. pyoxigraph calls it `b1`, and that can be a node of your data. As in RDFLib, the same
text gives the same node in all rows of a query; SPARQL 1.1 (17.4.2.9) wants another one for each
solution.

Some SPARQL functions follow RDFLib where the standard has an error. Another engine may give
nothing for `IRI(12)`, `IRI("abc")` without a `BASE`, `BNODE(12)`, `STRDT("a", "http://a/type")`,
`STRLANG("a", "nl"@en)` or `MD5("a"@en)`. SPARQL 1.1 allows such values in section 17.6. It
also leaves open how `ORDER BY`, `MIN` and `MAX` sort values of different types: as in RDFLib
they follow each other by the IRI of their datatype, and all numbers stand where `xsd:integer` does.

JSON-LD differs from releases up to 0.2.37 where an object repeats a member. The
last one counts, as in RDFLib. Those releases raised an error for a repeated
`@id`, `@value`, `@language`, `@context` or `@graph`, and kept all values of a
repeated property or `@type`. A warning in the log names the member, and also a
language that is no language tag, such as `"a b"`, whose value is left out.

**The scope of a JSON-LD context is RDFLib's**, also where the JSON-LD 1.1 specification
says something else:

- The context of a type also applies in the value of a term that has a `@context` of its
  own, and inside `@reverse`. It does not apply inside `@nest` or in the values of a term
  with `"@container": "@index"`.
- The `@context` of a term does not apply to the nodes in its value if it has
  `"@propagate": false`. Version 0.2.32 did apply it.

This has a price: 414 of the 426 W3C tests for reading JSON-LD 1.1 pass, and 421 did
before. The seven come from following RDFLib, which passes 276 of the 426 itself: four from
the scope of contexts, and three from ignoring terms without a valid IRI.

Versions 0.2.38 to 0.2.46 followed the specification in the first point. They read some
statements with another property, or dropped them, **without an error**.

Some rare JSON-LD documents are still read differently:

| Input | RDFLib | rdflib-turbo |
| --- | --- | --- |
| A node with several types | Uses the context of the first type only | Uses the contexts of all types, in alphabetical order |
| A type whose `@context` is `null` or contains `null` | Ignores that context | Removes the outer context |
| A type with a `@protected` context, and a term with its own `@context` that defines the same name | The protected definition wins | The definition of the term wins |
| A list item that names a term defined as `null` | Reads a relative IRI | Leaves a list node without `rdf:first` |
| A value of a term with `"@type": "@vocab"` that names a term without a valid IRI | Reads an IRI from the name | Leaves the statement out, with the warning |
| A term with `"@container": "@list"` and an IRI that is not valid | Uses the IRI | Leaves the list out, with the warning |
| A `@list` as the value of a reverse property | Reads it | Raises `ValueError` |
| `"@type"` of a value names something that is neither a term nor an IRI, such as `{"@value": "v", "@type": "x"}` | Gives a plain string | Resolves the name against the base IRI, as 0.2.32 did. If only the context rules above make the name undefined, RDFLib and the specification both give another literal |
| A list item, or a datatype, that needs a term without a valid IRI | Reads something that is no IRI | Raises `ValueError` |

**Formats without a reader of our own** are read by the parser registered with RDFLib, into
the same transaction: TriX (`trix`), HexTuples (`hext`), RDF Patch (`patch`), and every parser
that you or a package registers with `rdflib.plugin.register(name, Parser, ...)`. A parser
registered under a name of ours, such as `turtle`, is used instead of ours, as in RDFLib.
These parsers run in Python. They make their own literals, so RDFLib normalizes those: `"01"`
becomes the integer `1`. Three things differ from RDFLib:

| Input | RDFLib 7.6 | rdflib-turbo |
|---|---|---|
| A document that fails halfway | The graph keeps what was read before the error | The graph stays as it was. The parser gets a staged graph as its sink, not the object on which you called `parse` |
| HexTuples, or N-Quads, into a `Dataset` that has a default graph | Empties the default graph first | Keeps it |
| TriX bytes given as `data=` or as the source | Reads them as UTF-8, whatever the document declares | Reads them as a file with the same bytes, like RDF/XML below |

RDF/XML is read in the encoding that its byte order mark, `InputSource.setEncoding` or its
XML declaration names, as RDFLib does: UTF-8, UTF-16, ISO-8859-1, ISO-8859-15, Windows-1252
and every other encoding with one byte for each character that Python has. A `str` is already
decoded, so its declaration does not count. Bytes that are wrong in the encoding, and unknown
encodings, are an error and leave the graph as it was. Four things differ from RDFLib:

| Input | RDFLib 7.6 | rdflib-turbo |
|---|---|---|
| Bytes given as `data=` or as the source | Reads them as UTF-8, whatever the document declares, and fails for anything else | Reads them as a file with the same bytes. UTF-8 bytes that declare ISO-8859-1 are therefore read as ISO-8859-1: correct the declaration, or pass a `str` |
| A UTF-8 byte order mark and a declaration of another encoding | Follows the declaration, so `é` becomes `Ã©` | Raises `ValueError` |
| Shift_JIS, GB18030, Big5, EUC-JP and EUC-KR | Raises `ValueError` | Reads them |
| A name for UTF-8 or US-ASCII other than `UTF-8` and `US-ASCII`, such as `utf8` or `utf_8` | Refuses every character outside ASCII in a file | Reads every name that Python has for UTF-8 as UTF-8 |

## Transactional storage

```python
from rdflib_turbo import Store

with Store() as store:  # In-memory default
    with store.transaction() as tx:
        tx.parse(data='<urn:alice> <urn:name> "Alice" .')
        tx.update("INSERT DATA { <urn:alice> <urn:active> true }")
        assert len(tx) == 2  # Sees this transaction's writes
        assert len(store) == 0  # Readers see committed state
    assert len(store) == 2  # Committed at normal scope exit

with Store("./database") as store:  # Persistent RocksDB directory
    store.update('INSERT DATA { <urn:alice> <urn:name> "Alice" }')

with Store.read_only("./database") as store:
    assert store.query("ASK { <urn:alice> ?p ?o }")
```

`Store.read_only(path)` opens a store on disk that must exist already. Several processes can have it
open at the same time, and every write raises `RuntimeError`. It must not be open while a
process writes to the same directory: what is read then is undefined. Opening it can then fail with
`Corruption` or `IO error`, although the store is not damaged. Opening it again helped in every
such case of our test, at the latest the third time.

Exceptions abort the transaction. A native operation failure also aborts it if its
exception is caught inside the scope. Transaction handles become unusable after
exit. Parsing and updates outside a scope are individually atomic. Another writer
or close on the same handle fails immediately while a transaction is active.
Store queries use the default graph unless default_union=True is requested.
Named graphs and exact literal spelling/datatype identity survive commit and reopen.

A forked child process can parse, query and open transactions on graphs and stores in memory,
its own and its copy of what its parent had. Changes to that copy stay in the child.
New blank nodes, `UUID()` and `RAND()` differ between the parent and all its children.
A store on disk belongs to the process that opened it. In a child that is forked while it's
open, every read and every write raises `RuntimeError` before anything reaches the disk, and
closing it there does nothing. The child can open the same directory itself: with
`Store.read_only` while no process writes to it, or for writing after the parent has closed it.
Until then, opening it for writing is an error too. It can open other directories, also if another
thread of the parent was opening or closing a store on disk at the moment of the fork, or a thread that
used one was ending: a fork waits until that is done, and the whole Python program with it. That is usually about 0.1 second or less, but
it takes longer on a busy computer (at most 3.4 seconds in our test), on a slow disk, or if a store is
opened after a crash (2.6 seconds with 200,000 statements in one test).

A transaction that was open at the moment of the fork belongs to the parent: in the child, its
commands, a commit and writes to its store raise `RuntimeError`. If the store is in memory,
reads see the committed state. Rolling back or closing there does nothing and raises no error, so an exception or
`sys.exit()` inside the `with` block ends the child as usual.

**If you call `os.fork()` in a thread other than the main one, end the child with `os._exit()`,** as
`multiprocessing` does. If that thread just returns in the child after the child has opened a store on disk of its own,
the child doesn't end. Forking in the main thread is safe too.

**Fork while no other thread uses the graph or store in memory, or use the start method
`spawn`.** Load the data and fork before your threads start. If a thread of the parent reads or
writes a graph in memory during the fork, a child that uses that same graph can hang. The busier
that thread is, the more children hang: 10 of 18 while it wrote without a pause. On macOS
a child can also, rarely, get a wrong answer: a query found 0 statements in a graph that wasn't empty.
There is no error for this, and earlier versions have it too.

A child that only uses graphs it makes itself can, very rarely, still crash or hang if threads of the
parent parse or use transactions during the fork: 11 of 97,153 children on Linux. Most
of them ended in the system's own code for starting a thread, which a transaction needs. A SHACL validation in the child
can hang too, also with a graph of its own, if a thread of the parent was validating. With `spawn`
none of this happens.

Python wheels include RocksDB support; Store() still defaults to memory. Rust-only
builds enable persistence with `--features persistence`. Closing a store releases
its database handle. A directory has one open store for writing, in all processes together,
also if it is reached by another path, a link or a second mount.

**Don't open one directory with `rdflib_turbo` and `pyoxigraph` (or `oxrdflib`) in one process
at the same time.** On Linux and macOS both open it. Statements disappear without an error, or
the store can't be opened again. Each library has a RocksDB of its own, and the system refuses
a second writer only in another process.

Don't move, replace or delete the directory while the store is open. On Linux and macOS every
later write raises `RuntimeError` and changes nothing. Close the store, and open it where the
directory is now, with everything that was written before. Do that also if the directory is back at
its path: if RocksDB needed a file in the meantime, writes stay an error until then.

**Close the store before you put a new directory at the old path.** RocksDB also writes files in the
background, even after a read. If there is a new directory at the old path, such a file ends
up there, and neither directory can be opened afterwards. Windows refuses to move the directory.

Store and transaction inference use the existing rdfs, owlrl
and both compatibility modes directly on the native transaction:

```python
with Store() as store:
    with store.transaction() as tx:
        tx.parse(
            data="<urn:Child> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:Parent> . <urn:alice> a <urn:Child> ."
        )
        tx.infer(inference="rdfs", destination="urn:inferred")
        assert tx.query("ASK { GRAPH <urn:inferred> { <urn:alice> a <urn:Parent> } }").askAnswer
```

Inference reads the union of graph contexts and writes to the requested
destination (the default graph when omitted). `output` selects what it writes:

| `output` | The destination receives |
| --- | --- |
| `InferenceOutput.ORDINARY` (default) | New RDF facts only: no literal subjects, and nothing the call already read |
| `InferenceOutput.GENERALIZED` | What Python owlrl writes: also generalized statements with a literal subject, such as `"lit" owl:sameAs "lit"`, which are not valid RDF, and, for `rdfs` and optional axioms, asserted statements repeated in a separate destination |

Both derive the same ordinary conclusions. Select `GENERALIZED` to reproduce
Python owlrl's output, except where owlrl has a bug; owlrl-turbo and pyshacl-turbo
do. See [ADR 0089](https://github.com/legra-ai/rdflib-turbo/blob/main/docs/adr/0089-select-inference-output.md)
and, for the bugs,
[Bugs of owlrl](https://github.com/legra-ai/rdflib-turbo/blob/main/docs/owlrl-bugs.md).
Inference sees pending updates;
errors abort the entire transaction. Standalone store.infer(...) is atomic.

The RDF list of an OWL axiom can be incomplete, for example when only part of an
ontology is loaded, or have cells with several values, for example after `owl:sameAs`.
A list is complete when every cell has `rdf:first` and `rdf:rest`, with `rdf:nil` after
the last one.

| List | Result |
| --- | --- |
| Incomplete, missing or empty | nothing follows where all members count: being in the class of an `owl:intersectionOf`, `owl:hasKey` and `owl:propertyChainAxiom`. owlrl uses the members that it finds |
| Incomplete | the other conclusions stay, because they hold for each member by itself: the members of an `owl:unionOf` or `owl:oneOf`, the superclasses of an `owl:intersectionOf`, and the pairs of `owl:AllDifferent`, `owl:AllDisjointProperties` and `owl:AllDisjointClasses` |
| Several values in one cell | each value counts, whatever the order of the statements. They are alternatives, never two members. owlrl uses only the first value in the graph |
| A loop | `ValueError` with the name of the list, as in owlrl |

See the [direct inference contract](docs/adr/0008-direct-transaction-inference.md).
Dataset, Store and Transaction also accept `axiomatic_triples=True` and
`datatype_axioms=True` on `infer`; Dataset supports these flags on `infer_delta`
as well. Both flags default to false and apply only to that invocation. They add
the selected reference RDFS/OWL-RL axiom tables before reasoning. With
`axiomatic_triples=True`, `rdfs` and `both` describe `rdf:_1` up to the largest
`rdf:_n` that the graph uses. When that number is above 100,000, they describe only
the numbers that the graph uses, without an error or a warning. Programmatic
results retain generalized RDF terms, including literal subjects; document
formats keep their own syntax contracts. Global Python datatype-conversion hooks
are not supported. See the [axiom options contract](docs/adr/0038-per-call-inference-axioms.md).
The low-level Store has no namespace-binding API. Graph and StoreDataset
provide namespace management through their RDFLibStore adapter, without
registering a named RDFLib storage plugin.
Compiled pyshacl-turbo shapes validate Store and open Transaction directly;
stored data is never copied into Dataset for inference or validation.

The shared native engine includes `sh:singleLine` from the
[SHACL 1.2 Core Working Draft of 14 October 2026](https://www.w3.org/TR/2026/WD-shacl12-core-20261014/#SingleLineConstraintComponent).
Borrowed Graph and StoreDataset validation retains literal identity and reports
the draft constraint through the same native owner. This selected, at-risk draft
coverage does not establish complete SHACL 1.2 conformance.

```python
from pyshacl_turbo import compile_shapes
from rdflib_turbo import Store, ValidationError

shapes = compile_shapes("""@prefix sh: <http://www.w3.org/ns/shacl#> .
  <urn:S> sh:targetNode <urn:s>;
    sh:property [sh:path <urn:name>; sh:minCount 1].""")
with Store("./database") as store:
    with store.transaction(shapes=shapes, iterate_rules=True) as tx:
        tx.parse(data='<urn:s> <urn:name> "Alice".')
        tx.infer(inference="rdfs")
```

The gate runs after the body and commits only after a conforming report has been
constructed. Nonconformance raises ValidationError carrying report and text,
and aborts all pending writes, inference and rule additions. Exceptions abort
the same owner; caught native execution or report-processing errors leave the
transaction closed. Direct shapes.validate(tx) returns a report and lets the
caller choose acceptance. Companion facades share the provider's one compiled
engine and compiled program types.

![Borrowed reads and transaction validation commit gate](https://raw.githubusercontent.com/legra-ai/rdflib-turbo/main/crates/engine/src/architecture.svg)

Oxigraph buffers the transaction delta in memory. The base dataset is not copied
for rollback; transaction changes, parsed input documents and materialized query
or serialization results can still be large. See the
[storage decision](docs/adr/0006-exact-term-transactional-store.md) and
[transaction ownership contract](docs/adr/0007-store-api-and-scoped-transactions.md).

## Inference and SHACL

```python
from owlrl_turbo import expand
from pyshacl_turbo import validate

expand(data, inference="rdfs", inplace=True)
conforms, report, text = validate(data, shacl_graph="shapes.ttl")
```

SHACL Core 1.2 conditional shapes are selected explicitly by passing
`conditional_shapes=True` to the companion's `validate()`, `compile_shapes()` or
`shacl_rules()`. The compiled program shares those semantics for both native
shapes and native data inputs. Default compilation retains pySHACL behavior;
`advanced=True` alone does not enable Core conditions. See the companion's
[conditional-shape coverage](https://github.com/legra-ai/pyshacl-turbo#readme).

This shared companion path accepts Dataset, Graph, Store and Transaction owners.
Graph views retain their selected physical scope; Dataset validation reads its
union. StoreDataset is the same class as Dataset. `Dataset.from_rdflib(graph)`
copies RDFLib and native inputs alike, so it also accepts what `rdflib.Graph()`
builds under the import alias. The result is independent of its input; a Graph
of either kind fills the default graph. Use the native object itself, not a copy,
when no second owner is needed.

If a program put another graph in `default_graph` of a `Dataset`, `Dataset.from_rdflib(dataset)`
makes that graph of RDFLib the unnamed one, so queries read it, as in RDFLib. The unnamed graph of
RDFLib becomes a graph with the name `urn:x-rdflib:default`, and `to_rdflib()` then loses its
statements. For a `Dataset` of our own, queries read the unnamed graph, and `Dataset.from_rdflib`
keeps all graphs but forgets the choice. With N3 formulas, queries read the chosen graph, as in
RDFLib, and `Dataset.from_rdflib` keeps the choice. `to_rdflib()` puts the chosen graph and the
unnamed one together. `copy()`, `deepcopy` and `pickle` keep all graphs and the choice.

The canonical-facade integration requires coordinated provider and companion
artifacts with matching runtime and engine identities; installed-wheel acceptance
of this source integration remains pending. Parsing,
in-place inference and ordinary validation retain the same native data object.
Only the validation report becomes an RDFLib graph. Rules stage changes privately
and commit only after success when inplace=True is requested. See
[the SHACL ownership ADR](docs/adr/0004-dataset-owned-shacl.md),
[the runtime ADR](docs/adr/0001-shared-native-runtime.md) and
[source provenance](vendor/README.md).

`sh:uniqueValuesFor` accepts a property IRI or a list of property IRIs. It checks
exact, complete property-value sets against the shape's declared targets, including
nested validation and explicitly supplied focus nodes. Nodes with no values for
any listed property are exempt. Each duplicate produces one result per constraint;
malformed property declarations fail during compilation. Validation uses bound
property/object reads against the borrowed input and retains its graph scope.

Shape-level `sh:condition` declarations remain annotations in the pySHACL
compatibility profile: they do not suppress validation of the shape's constraints.
Their native IRI, blank-node and literal metadata is retained by the shared
structural reader. This does not enable Core 1.2 conditional-shape execution.
Existing SHACL-AF rule conditions keep their separate behavior, following
[the vocabulary policy](docs/adr/0078-ignore-unknown-shacl-vocabulary.md).

Requires Python 3.11–3.15. New native wheels cover macOS 11+ on Apple Silicon,
Linux x86-64/ARM64, and Windows x86-64. Intel macOS is not supported; existing historical
release files remain available.
Source builds require Rust 1.99.1, a C++20 compiler and libclang. Both project code and
extracted inference code are MIT OR Apache-2.0; vendored sources retain licenses.
Copyright 2026 DataRoad Inc, Delaware, USA, trading as Legra.

## Queries and updates from others

As in RDFLib, SPARQL can reach further than your data, with the rights of your process:

- `LOAD <address>` in an update reads web addresses **and local files**.
- `SERVICE <address>` in a query or an update sends requests to any `http` or `https`
  address, also inside your network. The requests contain values from your graph.

If others may write the queries or updates that you run, restrict this. The means from
[RDFLib's security documentation](https://rdflib.readthedocs.io/en/stable/security_considerations/)
work here too:

- `rdflib.plugins.sparql.SPARQL_LOAD_GRAPHS = False` turns loading off. `LOAD <address>`
  then only copies the graph with that name, if the dataset has one, to the default graph.
  It has no effect on `SERVICE`.
- An opener that you install with `urllib.request.install_opener` handles all web
  requests, and can refuse them. It has no say over local files.
- If you check addresses, also check the one that a server redirects to. An audit hook
  gets each address. This opener refuses all redirects:

  ```python
  from urllib.request import HTTPRedirectHandler, build_opener, install_opener

  class NoRedirects(HTTPRedirectHandler):
      def redirect_request(self, request, file, code, message, headers, address):
          raise PermissionError(f"{request.full_url} redirects to {address}")

  install_opener(build_opener(NoRedirects))
  ```

- An audit hook (`sys.addaudithook`) sees `open` for every file and `urllib.Request`
  for every web request, and refuses it by raising an error.

`SILENT` hides such a refusal if the error is an `OSError`, such as `PermissionError`, but
reads nothing either. It also hides that an address can't be reached, and that an answer
or a document isn't valid or nests triple terms deeper than 32 levels. Each time a warning
goes to the log `rdflib_turbo`.

Every other error comes out at once, with and without `SILENT`: mistakes and limits on our
side, such as `TypeError`, `RecursionError` and `MemoryError`, and exceptions of your own
program. So a signal handler can end a `LOAD` or a `SERVICE` that takes too long. Let it
raise an exception of its own, not a `TimeoutError`: that is an `OSError`, and looks the
same as an address that doesn't answer. RDFLib's `LOAD` tries the next format after any
error, and its `LOAD SILENT` hides them all.

**Values of your graph can end up in the logs of other servers.** A `SERVICE` query shorter
than 600 characters is sent with `GET`, so its values are part of the address. RDFLib
usually sends them with `POST`.

`parse` of a document can also cause requests, for instance for the contexts of JSON-LD.

What is opened, and when:

| | `LOAD <address>` | `SERVICE <address>` |
|---|---|---|
| Addresses | `http`, `https`, `ftp`, `data` and `file`, and relative ones as local files | `http` and `https` only, and an address that a server redirects to |
| When | Before the first change of the update, also if a later operation then fails | Before the query or update runs, and only if there are rows that need an answer |
| Requests | One for each format that is tried until one fits, in the order Turtle, RDF/XML, N3, N-Triples. So a Turtle document takes one and an RDF/XML document two | One for every 100 different rows, or one for all of them. An update, and a query on a graph with N3 formulas, asks again if the graph changed meanwhile, at most five times in all |
| `SILENT` | Opens the same addresses. An error adds nothing | Asks the same. An error keeps the rows without the endpoint's data, with a warning in the log |
| Redirects | Followed, at most ten, to `http`, `https` and `ftp`, never to a file | The same. A query of 600 characters or more is sent with `POST`, and Python's `urllib` doesn't repeat it at the new address: use the final address |
| Time limit | None, unless you set `socket.setdefaulttimeout`. It then holds for each wait, not for the whole answer | The same |
| Limit on size | None. The document is held in memory | None. The answer is held in memory |

`parse` has the same limits. All of this is as in RDFLib, except that RDFLib never asks with
`SERVICE SILENT`, and asks once for each row. In a transaction that you opened, other writers wait until
the answer is there; otherwise nobody waits.

## Shameless plugs

Other open-source tools for RDF that we work on:

- [Triplify](https://ekgf.org/triplify/) turns CSV files, spreadsheets and other data dumps into RDF, without a mapping first.
- [GraphArch](https://ekgf.org/grapharch/) makes a documentation website or PDF from an ontology, SHACL shapes or a knowledge graph.
- [graphfmt](https://ekgf.org/graphfmt/) formats graph files so that a small change is a small diff, and converts them to other formats.
- [inference-engine](https://legra-ai.github.io/inference-engine/) finds what follows from your data with RDFS, OWL 2 RL and your own rules in SPARQL 1.2 RL, and checks it with SHACL 1.2, from the command line, Python or Rust.

## Development

Development uses native uv project commands and the committed `uv.lock`.
Run `make dev` to sync the project and test tools, then `make check`. Add or update
Python dependencies with `uv add`; run Ruff, mypy and pytest through `uv run`.
Build wheels and source distributions with `uv build`. The coverage and release
harnesses create isolated uv projects and install the exact built wheels.

The [native heap profiler and allocation budget](https://github.com/legra-ai/rdflib-turbo/blob/107a382acb42282069f5be3a58a51f687ef3e14e/docs/inference-memory.md) explain
phase-level memory measurements and the inference insertion journal.

The [shared companion-project benchmark suite](https://github.com/legra-ai/pyshacl-turbo/blob/main/benchmarks/companions.md)
compares parsing, serialization, queries, inference, conversion costs and complete
SHACL pipelines against the reference packages. With all three repositories as
siblings, run `make benchmark-companions`. It uses pinned published wheels and
separate timing and peak RSS workers; it does not use local editable builds.

Use `make dev` and `make check`. Releases are published only by the
verified GitHub Actions workflow; see [release instructions](docs/releasing.md).

```sh
make dev
uv run --locked --extra test ruff check python tests scripts
uv run --locked --extra test pytest
cargo fmt --check
cargo clippy -- -D warnings
```

### Coverage

Coverage badges update from successful main-branch CI measurements, including the
daily scheduled run. Python lines and branches are separate; Rust badges measure
owned native source exercised by Rust and Python integration tests.
Rust branch coverage and dependency/vendored-patch coverage are not measured by these badges.

CI requires 100% measured Python package line and branch coverage. Coverage is
separate from full API compatibility and standards conformance.

### Restricted standard numeric inference

`graph.infer(inference="owl2-rl-numeric-core")` selects exactly the shared
`numeric/dt-eq`, `numeric/dt-diff`, `numeric/dt-type2` and `numeric/dt-not-type`
clauses from `rdf-reasoning` 2.18.0. This is a restricted standard numeric mode;
`rdfs`, `owlrl` and `both` retain their Python-reference contracts.

The selected domain is XML Schema decimal, integer, its twelve built-in derived
integer types, float and double. Interpretation uses strict shared lexical
mapping, including signed zero, NaN and infinities. It consumes raw RDF lexical
forms without [XML Schema pre-lexical whitespace processing](https://www.w3.org/TR/2012/REC-xmlschema11-2-20120405/):
`NaN` is valid, while ` NaN ` is rejected atomically. Source terms retain their
original lexical forms. Distinct numeric spaces stay disjoint. Malformed or out-of-range literals in that domain abort the entire
native operation. Other literal datatypes and nested RDF triple terms are opaque.
`owl:real` and `owl:rational` are excluded from this OWL-RL numeric selection.

Equality/difference and membership consequences remain generalized triples with
literal subjects, so the default `InferenceOutput.ORDINARY` writes none of them;
select `GENERALIZED` to keep them. An asserted incompatible numeric type emits the existing
atomic diagnostic RDF and `last_inference.error_messages`, with the
`numeric/dt-not-type` identifier. Missing membership is never negative evidence.
Graph scope, Dataset union, named destinations and transaction rollback use the
same native ownership as other inference modes. Source data is streamed;
retained state scales with the distinct output delta and diagnostic messages.
Pairwise consequences can be quadratic; this is not a bounded-output guarantee.

This mode does not enable RDFS/OWL relational rules, equality substitution,
list/cardinality reasoning, `dt-type1`, nonnumeric datatypes, general facets or
other inconsistency rules. It rejects `axiomatic_triples=True` and
`datatype_axioms=True`. It is not a complete OWL-RL profile. The functional
`owlrl-turbo.expand` companion requires a matching provider release before
exposing this selector.
