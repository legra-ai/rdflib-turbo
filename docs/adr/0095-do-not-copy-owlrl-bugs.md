# ADR 0095: Do not copy the bugs of owlrl

Status: Accepted

The inference rules of rdflib-turbo give the results of
[owlrl](https://github.com/RDFLib/OWL-RL), the Python package for OWL 2 RL and RDFS
closures, except where owlrl has a bug. A result of owlrl is a bug when both
conditions hold:

- it is wrong by the [OWL 2 RL](https://www.w3.org/TR/owl2-profiles/#OWL_2_RL) or
  RDFS rule, or by the datatype, that it stands for, and
- owlrl's own code or documentation says that this case should work.

Everything else is behavior, also when it looks odd, and the rules have the same
behavior. When the intent of owlrl isn't clear, the result counts as behavior.

## Why

Code that moves from owlrl to these rules relies on how owlrl works. A bug is
different: owlrl itself promises another result, and a copy of the bug gives users
wrong conclusions about their data. The second condition keeps a difference of
opinion about a rule from becoming a correction.

## Invalid literals

The [lexical space](https://www.w3.org/TR/xmlschema11-2/#dt-lexical-space) of a
datatype is the set of its valid texts. For the datatypes that owlrl checks, the
rule dt-not-type reports a literal exactly when its text isn't in that set. The
standards define the set: XML Schema 1.1 part 2, RDF 1.1 Concepts for
`rdf:XMLLiteral`, and the `rdf:PlainLiteral` recommendation. For
`xsd:anyURI`, owlrl's check of a URI reference decides, except where the RFC that
owlrl names allows the text. The length of a text and the decimal context of the
caller don't change whether a literal is valid.

There is one deliberate exception, in the owlrl rules only. The texts `inf`, `-inf`
and `nan`, in exactly this spelling, are valid as `xsd:double` and `xsd:float`,
although XML Schema doesn't have them. RDFLib writes the valid `INF`, `-INF` and
`NaN` that way when it reads a file, and then nothing tells them apart.

## Incomplete lists

OWL 2 RL defines a list as cells that each have `rdf:first` and `rdf:rest`, with
`rdf:nil` after the last one. A rule that needs all members concludes nothing from an
incomplete list: `cls-int1`, `prp-key` and `prp-spo2`. A graph with a part of an
ontology therefore gets no conclusion that the whole ontology doesn't give.

The other rules use the members that are there, because each of their conclusions
holds for one member or one pair, however the list is completed. A list that is a loop
is an error in every rule that reads it.

## Several values in a list cell

A cell with several values of `rdf:first` or `rdf:rest` belongs to several lists: each
choice of one value per cell, on one path to `rdf:nil`, is one. OWL 2 RL matches every
one of them, and so do the rules. The result doesn't depend on the order of the
statements or on the step in which they arrive. The values of one cell are
alternatives, never two members. The number of lists can double with every cell, so a
rule searches the cells and never lists the combinations.

## Container axioms

The container axioms describe the properties `rdf:_1`, `rdf:_2` and so on. They
cover every number up to the largest one in the graph. When that number is above
100,000, they cover only the numbers that occur in the graph.
[RDF Semantics](https://www.w3.org/TR/rdf11-mt/) allows both. Every number adds four
axioms, and one statement can name any number, so the limit keeps a small graph from
causing a very large closure.

## Consequences

- The parity tests compare with owlrl's own classes plus only the corrections. Any
  other difference is a failure.
- The expected answers for invalid literals come from the standards, never from
  owlrl or this package. The exception is `xsd:anyURI`, where owlrl's check counts.
- owlrl-turbo, and pyshacl-turbo with `inference`, run these rules and have the same
  results. [ADR 0016 of owlrl-turbo](https://github.com/legra-ai/owlrl-turbo/blob/main/docs/adr/0016-do-not-copy-owlrl-bugs.md)
  has the same rule for that package.
- The container axioms and datatype aliases in [ADR 0038](0038-per-call-inference-axioms.md)
  and the diagnostics in [ADR 0040](0040-native-inference-diagnostics.md) follow this
  rule.
- [Bugs of owlrl that the inference rules don't have](../owlrl-bugs.md) has every
  difference and the details.
