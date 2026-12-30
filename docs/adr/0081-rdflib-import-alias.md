# ADR 0081: Serve `import rdflib` by default through a start-up overlay alias

Status: Accepted

## Evidence

rdflib-turbo is a drop-in replacement for RDFLib, but programs had to write
`import rdflib_turbo` to get the native graphs. Every turbo package is a drop-in
by default, and the `-turbo` import names are opt-in. pyshacl-turbo did this for
`import pyshacl` in its ADR 0049 (PH-32). This record does the same for `import
rdflib` (PH-37).

rdflib-turbo is not a reimplementation of RDFLib. It extends it: terms,
namespaces, parsers, serializers and the `Graph`/`Dataset` base classes are
the real `rdflib` distribution, a declared runtime dependency, and
`rdflib_turbo.Graph`/`Dataset` subclass them over the native store. So the
pyshacl-turbo pattern of binding the name to a separate compatibility package
does not fit: rdflib's own modules must keep importing `rdflib.term`,
`rdflib.graph` and the rest from the real package under their real names.

Three things were measured before choosing the design, with rdflib 7.6.0's own
test suite (9,736 cases from the 7.6.0 sdist, run from a copy outside the
source tree against the installed wheel, CPython 3.13, macOS arm64):

- With the alias off, 7,588 pass, 2,130 skip and 18 fail (environmental:
  network and optional plugins).
- A first design bound `rdflib.Graph` to `rdflib_turbo.Graph` itself. 1,481
  previously passing cases regressed; about 900 of them because
  `isinstance(g, rdflib.Graph)` became false for the ordinary graphs rdflib
  creates internally (`Graph.cbd`, parser and query results), which third-party
  code checks against `rdflib.Graph`.
- The design below brings the suite to 7,033 passing cases. Of the 572
  previously passing cases that do not pass, 260 are not comparable (288 N3 W3C cases are not
  collected because rdflib's manifest reader picks one of several
  `rdf:type` values in store order, and cases whose IDs embed random blank
  node labels); the rest are explicit refusals or the documented exact-term
  semantics: 93 `UnsupportedStoreError` (plugin and custom stores), 56
  `NotImplementedError` for formats Turbo does not parse (`hext`, `patch`,
  media-type format names), 48 exact `xsd:double` lexical forms (ADR 0006),
  and the native SPARQL processor's refusals (`SERVICE`, unsupported prepared
  algebra, unsupported options). No case regressed into a silent wrong answer
  that was not already a documented exact-term difference.

Interpreter start-up with the hook installed beside the real rdflib, owlrl
and the owlrl-turbo hook: `python -c pass` medians 25.3 ms with both hooks and
24.2 ms without them over 80 interleaved pairs; `-X importtime` attributes a
median of 0.13 ms to `rdflib_turbo_alias`. The hook loads neither rdflib nor
the native extension. `import rdflib` itself costs 120 ms with the overlay and
93 ms without it (median of 30), the difference being the native extension and
the rdflib-turbo package, loaded only by programs that import rdflib.

## Decision

**Drop-in is the default, as an overlay on the real rdflib.** The wheel
installs, beside the `rdflib_turbo` package:

- `rdflib_turbo_alias.py`, a standard-library-only module with an
  `AliasFinder` for the names `rdflib` and `rdflib.compare`, and
- `rdflib_turbo_alias.pth`, whose single line
  `import rdflib_turbo_alias; rdflib_turbo_alias.install()` runs when `site`
  processes `site-packages`.

`install()` inserts one finder at the front of `sys.meta_path`. For `rdflib`
it asks the path finder for the real package spec and wraps its loader: the
real `rdflib/__init__.py` executes under its own name, then
`rdflib_turbo._alias.apply` rebinds the two top-level names `rdflib.Graph`
and `rdflib.Dataset` and sets `rdflib.__turbo__ = True` and
`rdflib.__turbo_version__`. Nothing else in the package changes: apart from
`rdflib.compare`, described below, every `rdflib.<sub>` module,
`rdflib.graph.Graph`, `rdflib.ConjunctiveGraph`, terms, namespaces,
plugins and `rdflib.__version__` stay the real rdflib's. `rdflib.graph.Graph`
is deliberately not rebound: rdflib's own `Dataset` and `ConjunctiveGraph`
construct it over arbitrary stores, which the native class refuses.

**The overlay classes.** `rdflib.Graph` and `rdflib.Dataset` under the alias
are `rdflib_turbo._alias.Graph`/`Dataset`, whose metaclass `OverlayType`
(an `ABCMeta`, as rdflib's graph classes are ABCs):

- builds the native class when called, so `type(rdflib.Graph()) is
  rdflib_turbo.Graph` and `type(rdflib.Dataset()) is rdflib_turbo.Dataset`;
- answers `isinstance`/`issubclass` for the rdflib class it replaces, reading
  the method resolution order, so `isinstance(rdflib.graph.Graph(),
  rdflib.Graph)` stays true and `isinstance(rdflib.graph.ConjunctiveGraph(),
  rdflib.Dataset)` stays false, as in rdflib. The overlay class is a subclass
  of rdflib's class, not of the native class, so the native classes' ABC
  checks never consult it: `isinstance(ordinary, rdflib_turbo.Graph)` stays
  false and the turbo packages' native/ordinary dispatch is unchanged;
- leaves subclasses on rdflib: `class MyGraph(rdflib.Graph)` derives from
  `rdflib.graph.Graph`, exactly as without the alias. Subclasses rely on
  rdflib's internals (pySHACL's `RdfLibDataGraph` overrides `Dataset`
  properties); rebasing them onto the native class broke 418 pyshacl-turbo
  cases in a trial.

**`rdflib.compare` ignores the case of language tags in our own graphs.** RDF
compares language tags without regard to case, and rdflib-turbo keeps each tag as
written ([ADR 0097](0097-keep-the-spelling-of-language-tags.md)). RDFLib's comparison
functions hash and sort the text of terms, so they take `"x"@en-GB` and `"x"@en-gb`
for different values, and can call an exact copy of a graph with both spellings
different. The finder therefore wraps the loader of `rdflib.compare` too, and
`rdflib_turbo._compare.apply` adjusts the executed module:

- If one of the compared graphs is ours, RDFLib's algorithm reads both with their
  tags in lower case. This holds for `isomorphic`, `similar`, `graph_diff`,
  `to_canonical_graph`, and the equality and hashes of the `IsomorphicGraph` that
  `to_isomorphic` makes of our graph. Reading both the same way makes a comparison
  with an RDFLib graph right as well.
- The graphs that these functions return keep the tags as written. Only labels,
  hashes and comparisons use lower case.
- Graphs that are all RDFLib's own go through RDFLib's code unchanged. Names,
  signatures, result types, statistics and blank-node labels are RDFLib's in every
  case.

`rdflib.compare` is the only submodule with an overlay. It decides whether two graphs
are the same, so there the text of a tag gives a wrong answer, not only another
spelling.

**Native imports may come first.** The overlay resolves native constructors when
called, rather than importing the native graph/store modules while installing
the overlay. Those modules themselves import RDFLib, so eager constructor imports
create a cycle when an application imports `rdflib_turbo.Graph` or its graph/store
submodules before `rdflib`. Fresh-process tests and installed-wheel acceptance
exercise both orders; all orders retain the same native constructors and type checks.

**Every importer gets the overlay.** The finder serves `import rdflib` to
every importer: user code, pySHACL, OWL-RL and every other library that
depends on rdflib. That is the drop-in intent: a library that builds
`rdflib.Graph()` gets a native graph, and one that type-checks against
`rdflib.Graph` keeps accepting ordinary graphs. The turbo packages themselves
import their base classes from `rdflib.graph`, never from the top level, so
their behaviour does not depend on the switch; owlrl-turbo and pyshacl-turbo
follow the same rule.

**Unsupported RDFLib APIs fail with typed errors, never silently.**
Constructing `rdflib.Graph`/`rdflib.Dataset` with a store other than the
native ones (`"default"`, `"Memory"`, an `rdflib_turbo.Store` or
`Transaction`) raises `rdflib_turbo._alias.UnsupportedStoreError`, a
`TypeError` that names `rdflib.graph.Graph(store=...)` and the switch. Formats,
parser options and SPARQL features the native engine lacks keep their existing
explicit `NotImplementedError`, `TypeError` and `RuntimeError` refusals. There
is no fallback from a native graph to RDFLib's Python store or evaluator. If
the real rdflib is missing, `import rdflib` raises `TurboAliasError`, an
`ImportError` naming both distributions and the switch.

**Off switch.** `RDFLIB_TURBO_ALIAS=0` turns this alias off;
`TURBO_ALIAS=0` turns off every turbo package's alias. `0`, `false`, `no` and
`off` (any case) mean off; anything else, or unset, means on. The finder reads
the environment on every lookup, so setting it before the first `import
rdflib` suffices, and subprocesses inherit it. With the alias off, `import
rdflib` is exactly the real rdflib and `rdflib_turbo` is not loaded.

**Commands.** rdflib's own commands (`rdfpipe`, `sparqlquery`, `csv2rdf`,
`rdf2dot`, `rdfs2dot`, `rdfgraphisomorphism`) are installed by the real rdflib
and import `rdflib` by name, so they follow the switch without rdflib-turbo
owning their script files. The wheel adds an always-unambiguous `-turbo`
command for each (`rdfpipe-turbo`, ...), which installs a finder that ignores
the switches before running the same rdflib tool.

**Differential gates keep comparing with rdflib.** `tests/conftest.py`, the
Makefile and the workflows set `RDFLIB_TURBO_ALIAS=0` (and the owlrl and
pySHACL switches, because the companion suites run in the same environments).
The alias tests and the wheel acceptance check turn the overlay on explicitly.
The wheel acceptance check installs the release wheel beside the real rdflib
on Linux, macOS and Windows, checks the installed hook files against the
archive, the overlay on, both switches off, and that `rdfpipe` (alias on and
off) and `rdfpipe-turbo` agree. The W3C conformance ratchet runs with the
switch off and is unchanged.

## Consequences

Installing rdflib-turbo changes what `rdflib.Graph()` builds in that
environment, including inside other libraries; detectable through
`rdflib.__turbo__` and reversible with one variable.

Risks:

- The hook runs at every interpreter start. It must stay standard-library-only
  and constant-time.
- Code that passes plugin stores to `rdflib.Graph(...)` now gets
  `UnsupportedStoreError`; it must use `rdflib.graph.Graph(store=...)` or turn
  the alias off.
- Interpreters started with `-S`, embedded interpreters without `site`, and
  environments that skip executable `.pth` lines do not install the alias.
- `from rdflib.graph import Graph` is the real rdflib class. Only the
  top-level names and the functions of `rdflib.compare` are overlaid.
- The overlay of `rdflib.compare` uses RDFLib's internal class
  `_TripleCanonicalizer`. The tests compare its labels, hashes and statistics with
  RDFLib's, so an RDFLib release that changes them is noticed.
- With the alias off, `rdflib.compare` compares the text of tags in our graphs too.
  `rdflib_turbo.compare.isomorphic`, `to_canonical_graph` and `graph_diff` ignore the
  case either way; `similar` and `to_isomorphic` there are the functions of
  `rdflib.compare`.
