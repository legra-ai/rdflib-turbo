# ADR 0095: Do not copy the bugs of owlrl

Status: Accepted

The owner ruled on 2026-12-28: "when the original gives a wrong result and their
own docs or code says that it should be working, then its a bug in the original
right? And we should not carry over that bug then. But if its just how the
original works, then we should."

A result of owlrl 7.6.2 is a bug when both hold: it is wrong by the rule or
datatype that it stands for, and owlrl's own code or documentation says that this
case should work. Everything else is behaviour, and the native runtime keeps it.
owlrl-turbo's ADR 0016 has the evidence with line numbers, and the list of
behaviour that looks odd but stays.

This replaces the parts of ADR 0038 (container axioms, datatype aliases) and
ADR 0040 (rule quirks, conversion failures) that kept the results below.

| Part | owlrl 7.6.2 | Native runtime |
| --- | --- | --- |
| eq-diff2, eq-diff3, prp-adp | leave out every pair with the last member | compare every pair |
| cls-com message | names the complement class as the element | names the element |
| dt-type1 | declares a sameAs alias of a typed literal an rdfs:Datatype | declares only datatypes |
| dt-type2 | xsd:NMTOKEN below xsd:Name | xsd:NMTOKEN below xsd:token |
| dt-not-type | judges a text by what its Python converters accept | judges it by the lexical space of the datatype |
| datatype axioms | xsd:nonNegativeInteger and xsd:negativeInteger missing | present |
| container axioms | count triples, stop at the first gap | up to the largest rdf:_n of the graph |

## Lexical validity

For the datatypes that owlrl checks, dt-not-type reports a literal exactly when its
text isn't in the lexical space of its datatype: XML Schema 1.1 part 2, RDF 1.1
Concepts for rdf:XMLLiteral, and the rdf:PlainLiteral recommendation. RDF applies no
whitespace processing, so spaces around a number make it invalid. A number beyond the
range of xsd:double or xsd:float is valid.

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
