# Bugs of owlrl that the inference rules don't have

[ADR 0095](adr/0095-do-not-copy-owlrl-bugs.md) says when a result of owlrl is a bug
and when it is behaviour. This page has the differences and their details.
[The page of owlrl-turbo](https://github.com/legra-ai/owlrl-turbo/blob/main/docs/owlrl-bugs.md)
has the evidence with line numbers, and the list of behaviour that looks odd but
stays.

| Part | owlrl 7.6.2 | Native runtime |
| --- | --- | --- |
| eq-diff2, eq-diff3, prp-adp | leave out every pair with the last member | compare every pair |
| cls-com message | names the complement class as the element | names the element |
| dt-type1 | declares a sameAs alias of a typed literal an rdfs:Datatype | declares only datatypes |
| dt-type2 | xsd:NMTOKEN below xsd:Name | xsd:NMTOKEN below xsd:token |
| dt-not-type | judges a text by what its Python converters accept | judges it by the lexical space of the datatype |
| datatype axioms | xsd:nonNegativeInteger and xsd:negativeInteger missing | present |
| cls-int1, prp-key, prp-spo2 | use the members of an incomplete list that are there | conclude nothing from an incomplete list |
| container axioms | count triples, stop at the first gap | up to the largest rdf:_n of the graph |

## Lexical validity

For the datatypes that owlrl checks, dt-not-type reports a literal exactly when its
text isn't in the lexical space of its datatype: XML Schema 1.1 part 2, RDF 1.1
Concepts for rdf:XMLLiteral, and the rdf:PlainLiteral recommendation. RDF applies no
whitespace processing, so spaces around a number make it invalid. A number beyond the
range of xsd:double or xsd:float is valid.

For xsd:anyURI, owlrl's check decides, because its documentation names the RFC for
URIs and XML Schema has no syntax for them. The rules report a text that starts with
`:` or with `%` without two hexadecimal digits, and one with a host in broken square
brackets, such as `:a`, `%zz` and `http://[`. A text that starts with `?` is valid,
although owlrl reports it: RFC 3986 allows a reference with only a query. This check
is in the owlrl rules only.

As in owlrl, some literals are never checked: xsd:gYear, xsd:gYearMonth, xsd:gMonth,
xsd:gDay, xsd:gMonthDay and xsd:duration in every closure, and all literals in a
closure with only the `rdfs` rules.

A text of any length is checked, in a time that grows with its length only.
`xsd-datatypes` reads at most 1 MiB and computes the value, so it gets numbers and
dates with their digits shortened. The rules for text and binary datatypes are here,
and a test compares them with `xsd-datatypes` for short texts.

One deliberate exception, in the owlrl rules only: exactly `inf`, `-inf` and `nan`
are accepted for xsd:double and xsd:float. RDFLib writes the valid `INF`, `-INF`
and `NaN` that way when it reads a file, and then nothing tells them apart. The
lexical spaces themselves and `xsd-datatypes` don't have this exception.

RDFLib replaces some texts when it creates a literal, and the original is gone: an
invalid xsd:base64Binary such as `!` becomes the empty text, any unknown xsd:boolean
becomes `false`, and `1_0` as xsd:integer becomes `10`. The new texts are valid, so
nothing is reported for a graph that RDFLib has read. Dataset, Store and Graph keep
the text of everything that they read themselves, and it is reported. RDFLib keeps
most of these texts too with `rdflib.NORMALIZE_LITERALS = False`.

Only validity changes. How values are compared and written stays the same, and
xsd:decimal, xsd:double and xsd:float still raise the status flags of the caller's
decimal context that owlrl's conversion raises. The caller's precision, rounding
and traps no longer change which literals are valid.

## Incomplete lists

A list is complete when every cell has rdf:first and rdf:rest, with rdf:nil after the
last one. That is how OWL 2 RL defines LIST, and owlrl calls its rules the rules of
OWL 2 RL.

| Rule | Incomplete list | Why |
| --- | --- | --- |
| cls-int1, prp-key, prp-spo2 | nothing | need all members; a missing one can change the conclusion |
| cls-int2, scm-int | each member that is there | an instance of the class is in each member |
| cls-uni, scm-uni, cls-oo | each member that is there | each member is enough by itself |
| eq-diff2, eq-diff3, prp-adp, cax-adc | each pair that is there | each pair is different or disjoint |

A loop is a ValueError in every rule that reads the list, as in owlrl. The error names
the list. A loop in a list that no rule reads stops nothing. When a cell has several
`rdf:rest` values, a loop behind any of them is an error, whatever the order of the
statements.

A cell with several values of rdf:first or rdf:rest makes several lists: each choice of
one value per cell, on one path to rdf:nil, is one. OWL 2 RL matches all of them, so
cls-int1, prp-key and prp-spo2 conclude what any of these lists gives. eq-diff2,
eq-diff3, prp-adp and cax-adc report two cells when any of their values contradict. Two
cells of AllDifferent get one message; for the other two axioms, each individual gets
one. Two values of one cell are alternatives and no pair.

owlrl uses the first value that `Graph.value` returns, which with RDFLib's memory store
is the one that was added first. In each of these rules, owlrl therefore finds a
conclusion with one order of the statements and misses it with another one. Its
documentation has no text about this.

As in owlrl, rdf:first of rdf:nil itself counts as a member in the rules that use the
members that are there.

## Container axioms

One statement can name any rdf:_n, and every described number adds four axioms. Up
to 100,000 the axioms cover rdf:_1 to the largest number. When the largest number
is above that, they cover only the numbers that occur in the graph. RDF Semantics
allows both.

Above the limit there is no error and no warning, and the closure costs nothing extra.
Just below it, a graph with only rdf:_100000 is the worst case for one statement. On an
Apple silicon Mac, `both` takes about 19 seconds of processor time and 610 MiB of
memory at its peak, and `rdfs` 3.5 seconds and 370 MiB. owlrl describes nothing for
that graph. For a graph that uses every number up to 100,000, owlrl 7.6.2 takes 471
seconds and 1.3 GiB with `both`.

## Evidence

The expected answers for lexical validity come from the standards: a table with
valid and invalid texts at the limits of each datatype. The other closure parity
tests compare with `tests/corrected_owlrl.py`: the original classes with only these
corrections, so all other output still has to match.

pySHACL runs the same closure classes before it validates. Validation with
`inference` therefore has the corrected results as well.
