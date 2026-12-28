Functional alpha of rdflib-turbo.

## N3 formulas in a Dataset have changed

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

`Graph` reads N3 formulas too, and both read variables (`?x`), as RDFLib does. Such a graph uses RDFLib's own `Memory` store from then on, and has RDFLib's speed. All other graphs stay as fast as they were.

**On such a graph SPARQL `LOAD` works, as in RDFLib. So an update can reach other servers and local files there: do not run updates from people you do not trust.** `SERVICE` raises an error on it, also with `SILENT`.

For SHACL validation of a `Dataset` with formulas you need the next version of pyshacl-turbo. owlrl-turbo refuses graphs with formulas or variables with a clear error. The README lists the details and the remaining differences.

## Corrections in writing graphs

**Turtle, long Turtle and N3 written by versions up to 0.2.52 can contain too many statements.** It happens at random, depending on the generated names of the blank nodes, when a list hangs below a blank node that is used twice, is part of a circle of blank nodes, or shares its cells. RDFLib 7.6.0 has the same fault. For example, `:s :p _:o . :t :p _:o . _:o :q [ :r ( :a :b :c ) ] .` was wrong in about one of three attempts. TriG, N-Triples, N-Quads and `xml` were not affected.

**JSON-LD and `pretty-xml` had similar faults, also in RDFLib 7.6.0.** JSON-LD repeated a list for every node that mentions it, and left out blank nodes that only mention each other. `pretty-xml` lost the statements of a blank node that is used twice more than three levels deep, and the literals in lists. SHACL reports can contain all of this. A JSON-LD document of a `Dataset` could also turn its default graph into a graph without a name.

If you have such files, write them again. Output that was correct stays the same. JSON-LD of about 100,000 statements is 15 to 30% faster to write, and `pretty-xml` 30 to 60% slower, because it now checks each list and writes what it left out. Turtle and N3 take about 5% more work.

The same versions wrote `"1"^^xsd:boolean` as the integer `1` in Turtle, TriG and N3, and `"1."^^xsd:decimal` and `""^^xsd:boolean` as text that cannot be read, as well as strings of several lines that end with a backslash and a quote. RDFLib writes such a string in the same invalid way, but its own reader accepts it. JSON-LD with the doubles `INF` and `NaN` could not be read back. All these values now keep their text and datatype.

## Corrections in SHACL validation

**SHACL reports follow the specification in five places where they, like pySHACL 0.40.2, did not.** The message of a constraint component, and a `?message` that a query gives, now reach the report instead of a general text or the declared message. A blank node no longer passes `sh:minLength 0`. A constraint query that cannot be parsed is a validation failure and no longer another error, so `pyshacl_turbo.validate` returns it and `compile_shapes` raises `ValidationFailure`, instead of `ValueError`. A constraint whose component has no validator for that kind of shape is ignored instead of raising `NotImplementedError`. When shapes are compiled, the log `rdflib_turbo.shacl` gets a warning for each such shape and component; Python shows it on stderr unless you configure logging. The report does not change.

**A subquery in a constraint query that counts no longer hides a parameter.** In the query of a component, `{ SELECT $this (COUNT(?x) AS ?n) WHERE { … } GROUP BY $this } FILTER (?n > $max)` never gave a result, because `$max` lost its value outside the subquery. The same happened to `$currentShape`. Such shapes can now report violations that they missed.

**A subquery has to return the parameters and the `$value` that it uses**, as SHACL 1.0, appendix A, says and as was already so for `$this`. Otherwise validation fails with a text that names the variable. Add it to the `SELECT` of the subquery. The appendix also asks for those that the subquery does not use, but they cannot change its result and can be left out, and so can `$currentShape` and `$shapesGraph`. A query with `SELECT (?x AS ?this)` now also gets a clear text.

Native exact-term RDF Dataset with parsing, serialization, SELECT/ASK/CONSTRUCT/DESCRIBE, atomic inference and explicit RDFLib conversion. Twenty-five platform wheels cover CPython 3.11 through 3.15, with a separate native wheel for each interpreter and platform.

The dataset runtime is shared with [owlrl-turbo](https://github.com/legra-ai/owlrl-turbo) and supports borrowed native SHACL validation through [pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo). Default-graph inference journals additions instead of cloning all six indexes, and retains only distinct new statements per round. Failure atomicity, graph destinations and exact term identity are preserved. An opt-in phase heap profiler and a required native allocation budget accompany the installed-wheel pipeline benchmarks.

This is a limited alpha API, not a complete drop-in replacement. See the README and ADRs for scope, intentional reference differences and remaining work. No performance claim is made.

Describes pyshacl-turbo, rdflib-turbo and owlrl-turbo only as companion turbo
projects. They are independent of the Legra platform. Reuse of public legra-ai
repositories does not imply platform membership.
