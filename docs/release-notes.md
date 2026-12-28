Functional alpha of rdflib-turbo.

**Turtle, long Turtle and N3 written by versions up to 0.2.51 can contain too many statements.** It happens at random, depending on the generated names of the blank nodes, when a list hangs below a blank node that is used twice, is part of a circle of blank nodes, or shares its cells. RDFLib 7.6.0 has the same fault. For example, `:s :p _:o . :t :p _:o . _:o :q [ :r ( :a :b :c ) ] .` was wrong in about one of three attempts. TriG, N-Triples, N-Quads and `xml` were not affected.

**JSON-LD and `pretty-xml` had similar faults, also in RDFLib 7.6.0.** JSON-LD repeated a list for every node that mentions it, and left out blank nodes that only mention each other. `pretty-xml` lost the statements of a blank node that is used twice more than three levels deep, and the literals in lists. SHACL reports can contain all of this. A JSON-LD document of a `Dataset` could also turn its default graph into a graph without a name.

If you have such files, write them again. Output that was correct stays the same. JSON-LD of about 100,000 statements is 15 to 30% faster to write, and `pretty-xml` 30 to 60% slower, because it now checks each list and writes what it left out.

The same versions wrote `"1"^^xsd:boolean` as the integer `1` in Turtle, TriG and N3, and `"1."^^xsd:decimal` and `""^^xsd:boolean` as text that cannot be read, as well as strings of several lines that end with a backslash and a quote. RDFLib writes such a string in the same invalid way, but its own reader accepts it. JSON-LD with the doubles `INF` and `NaN` could not be read back. All these values now keep their text and datatype.

Native exact-term RDF Dataset with parsing, serialization, SELECT/ASK/CONSTRUCT/DESCRIBE, atomic inference and explicit RDFLib conversion. Twenty-five platform wheels cover CPython 3.11 through 3.15, with a separate native wheel for each interpreter and platform.

The dataset runtime is shared with [owlrl-turbo](https://github.com/legra-ai/owlrl-turbo) and supports borrowed native SHACL validation through [pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo). Default-graph inference journals additions instead of cloning all six indexes, and retains only distinct new statements per round. Failure atomicity, graph destinations and exact term identity are preserved. An opt-in phase heap profiler and a required native allocation budget accompany the installed-wheel pipeline benchmarks.

This is a limited alpha API, not a complete drop-in replacement. See the README and ADRs for scope, intentional reference differences and remaining work. No performance claim is made.

Describes pyshacl-turbo, rdflib-turbo and owlrl-turbo only as companion turbo
projects. They are independent of the Legra platform. Reuse of public legra-ai
repositories does not imply platform membership.
