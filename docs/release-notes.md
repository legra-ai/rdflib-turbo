Functional alpha of rdflib-turbo.

## Corrections in SHACL

**`sh:class` accepted literals after inference, so violations were missed.** `rdfs:range` says that every value of a property is an instance of a class. With `inference="rdfs"`, `"owlrl"` or `"both"`, the text `"x"` in `ex:a ex:p "x"` then became an instance of the range of `ex:p`, and `sh:class` was satisfied. By the SHACL standard (section 4.1.1) a literal never satisfies `sh:class`, and pySHACL reports it too. Inside `sh:not`, `sh:xone` or `sh:qualifiedMaxCount` it was the other way around: violations were reported that did not exist.

Validate your data again if all of this is true:

- you validated with inference, or the inferred facts were already in the graph;
- the data was a `Graph` or `Dataset` of rdflib-turbo. Text and files were not affected;
- the shapes use `sh:class`, directly or in a shape they refer to, for a property that can have literals as values.

All earlier versions of pyshacl-turbo with rdflib-turbo have this fault. A literal can still be a target of `sh:targetClass`, as in pySHACL.

## Corrections in SPARQL

**`BNODE("label")` now gives a new blank node in each row. Check queries that use it to make one node per name.** Within one row the same label still gives the same node. This is what SPARQL 1.1 says (17.4.2.9). Earlier versions gave the same node in every row, as RDFLib does. If you want one node for each name, write an IRI: `BIND(IRI(CONCAT("urn:name:", ENCODE_FOR_URI(?name))) AS ?node)`. Or make the nodes in a subquery at the start of the pattern: `{ SELECT ?name (BNODE() AS ?node) { ?x :name ?name } GROUP BY ?name } ?s :name ?name .`

**SPARQL queries and SHACL shapes that compare booleans gave wrong results in earlier versions.** `true > false` was an error, so `FILTER(?v > false)` found nothing, and SHACL constraints with such a filter reported no violation. `sh:minInclusive`, `sh:maxExclusive`, `sh:lessThan` and the like reported violations that did not exist. `false` is now smaller than `true`, as in SPARQL 1.1 and RDFLib. Validate again if your shapes compare booleans.

**SHACL shapes that add a duration to a date could miss violations.** In the SPARQL of a shape, `?end > ?start + "P1M"^^xsd:yearMonthDuration` could be an error for a valid date, `dateTime` or time, and then the data conformed. It depended on the names of the variables. Queries with `Graph.query` were not affected. Validate again if your shapes calculate with dates.

**SHACL-SPARQL constraints with an `OPTIONAL` inside an `OPTIONAL` could miss a violation or report one that isn't there.** It happened if a later pattern sets a variable that the inner `OPTIONAL` uses too. An example is `?office a :Office OPTIONAL { ?team a :Team OPTIONAL { ?team :partOf ?office } } $this :worksAt ?office`: `?team` got a value for each office, although the only team belongs to another one. With `FILTER (!BOUND(?team))` the person in an office without a team was missed, and with `FILTER (BOUND(?team))` that person was reported. `?team` now stays unbound there, as in pySHACL.

**`ORDER BY`, `MIN` and `MAX` over values of several types are now reliable.** Numbers mixed with strings of digits could stop the query with a `PanicException`. Values of different types follow each other by the name of their type, as in RDFLib: booleans, dates, numbers, strings and so on. A comparison with `NaN` is now false instead of an error.

**SPARQL calculates with large numbers.** Integers beyond 64 bits and long decimals can be compared with other numbers, added, subtracted, multiplied, divided, summed, averaged and sorted. `=`, `!=`, `IN` and `NOT IN` also work with a text, a boolean or a date on the other side.

**`MIN`, `MAX`, `SAMPLE` and `DISTINCT` keep the exact terms.** `MIN`, `MAX` and `SAMPLE` return the value as it is in the data, so `"1"^^xsd:long` stays `xsd:long`. `SUM(DISTINCT ...)` and `AVG(DISTINCT ...)` leave out equal terms, no longer equal values: `"1"^^xsd:long` and `"01"^^xsd:integer` both count. `ORDER BY` puts texts without a language first and then sorts by language: a list with labels in several languages can get another order. `xsd:integer(" 1 ")` is 1, and `=` works for two values of `xsd:token`, `xsd:normalizedString` or `xsd:language`.

**`GROUP_CONCAT` gave no value at all if one of the values was a number, a date, an IRI or missing.** It now joins the texts of all values and leaves out missing ones, as RDFLib does: 1, "b" and an unbound variable give `1 b`. The result no longer has a language if all texts have the same one, as in RDFLib and the W3C tests.

**One missing value no longer makes `SUM`, `AVG`, `MIN` and `MAX` give nothing.** They leave it out, as RDFLib does. This happened often with `OPTIONAL`. A value of the wrong type still gives no result: the average of 1, "a" and 3 is unbound, as the W3C tests want, where RDFLib gives 2. By the standard a missing value is an error too; section 17.6 allows a value instead.

**Three smaller SPARQL corrections.** A text with a language is true as a condition, so `FILTER(?label)` keeps `"a"@en`, as in SPARQL 1.1 and RDFLib. The draft of SPARQL 1.2 makes this an error. `?x IN ()` is false and `?x NOT IN ()` true for IRIs and dates too. `<urn:a> <= <urn:a>` is an error like every other comparison of IRIs, so a filter no longer keeps such rows.

**`IRI`, `BNODE`, `STRDT`, `STRLANG`, `MD5`, the `SHA` functions and `LANGMATCHES` accept more types.** They gave nothing for a number, a date or a text with a language, for `STRDT("a", "http://a/type")` and `STRLANG("a", "nl"@en)`, and for `IRI("abc")` without a `BASE`. RDFLib returns a value for these, and so does rdflib-turbo now. The SPARQL standard has an error there, so other engines may give nothing. Where a W3C test demands the error there is still no value: `STRDT` of a number, a date or a text with a language, and `STRLANG("a", "")`.

**SHACL shapes with SPARQL could give wrong results in two more cases.** Validate again if your shapes have them.
- **`EXISTS` or `NOT EXISTS` with a subquery.** In `$this :child ?c . FILTER NOT EXISTS { { SELECT $this ?n { ?c :name ?n } } }` the subquery did not see `?c`, so one child with a name hid all children without one. A condition in such a subquery still doesn't see `?c`, as in pySHACL and RDFLib, unless the subquery returns it.
- **A path with `*` or `?`.** `$this :p* ?value` found nothing for a target node that is not in the data.

**`HAVING` finds the groups for a variable that is not in `GROUP BY`.** `GROUP BY ?s HAVING(?age > 5)` never gave a row. It now uses one of the values of `?age` in the group, as SPARQL 1.1 (18.2.4.1) and RDFLib do. With `initBindings`, a `SELECT` with groups can use the given value: `SELECT ?s ((COUNT(?x) - ?max) AS ?rest)` was refused.

**A group in a query no longer sees the variables of the group around it.** In `?s :age ?v . { BIND(?v + 1 AS ?z) }` the inner group has no `?v`, so `?z` has no value. This applies to `BIND`, to the condition of an `OPTIONAL` in a nested group, and to a subquery, which hides the variables that it does not return. A filter in a nested group of `EXISTS` does see the row outside `EXISTS`; a subquery in `EXISTS` still works as in RDFLib. It is what SPARQL 1.1 says (18.2.1) and other engines do; RDFLib 7.6.0 lets some variables through, so results can differ from RDFLib. Move the `BIND` out of the braces to use the outer variable. Values in `initBindings` are visible everywhere, as before.

**A row of `VALUES` stays when a following `OPTIONAL` finds nothing for it.** `VALUES ?s { :a :absent } OPTIONAL { ?s :p ?o }` could lose the row of `:absent`, as RDFLib still does.

**Two groups that give one variable different values no longer make a row, and joins with a subquery keep duplicates.** RDFLib keeps the value of the outer group, and loses equal rows.

**Paths with `*` and `?` find the fixed term itself, also when it is not in the graph.** `<urn:a> :p* ?o` always includes `<urn:a>`, as in RDFLib and the standard. Inside `EXISTS` this also holds for a value of the row outside.

**`xsd:string` writes the value.** `xsd:string(1E0)` is `1`; `STR(1E0)` stays `1E0`. Dates in UTC end with `Z`.

**Some valid queries were refused.** `TRUE` and `False` can be written with capitals. `CONSTRUCT`, `ASK` and `DESCRIBE` accept `GROUP BY`. `SELECT (COUNT(?v) AS ?n) (?n + 1 AS ?next)` works.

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

## More formats to read

**`Graph().parse("https://…")` now reads what a web server sends as `text/turtle`, `application/n-triples`, `application/n-quads`, `application/trig` or `text/n3`.** Every earlier version raised `NotImplementedError` for these, and also for `format="text/turtle"` and the other media types, although RDFLib reads them all. If the server sends another type, such as `text/plain`, the extension of the address decides, as in RDFLib.

**On a `Dataset(default_union=True)`, the `WHERE` of an update now searches all graphs, as in RDFLib and as queries already did.** Until now it searched only the default graph, so that an update could change nothing without an error. What it inserts or deletes without `GRAPH` is still only in the default graph. Without `default_union` nothing changes.

RDF in TriX, HexTuples and RDF Patch can now be read too, with RDFLib's own parsers, and so can formats for which you register a parser yourself. An unknown format raises RDFLib's `PluginException` instead of `NotImplementedError`, and `publicID` no longer decides the format.

## Violations that SHACL validation missed

**Earlier versions could miss violations, without an error, in SHACL constraints in SPARQL that count or aggregate. Validate again if you use such constraints.** A parameter of a constraint component, `$currentShape` and `$shapesGraph` had no value after the grouping: in `HAVING`, in an expression of the `SELECT`, in `ORDER BY` and outside a subquery that aggregates. So this usual way to write "at most $max values" never gave a result:

```sparql
SELECT $this WHERE { $this ex:p ?x } GROUP BY $this HAVING (COUNT(?x) > $max)
```

Queries with a number in the place of `$max`, or with `GROUP BY $this $max`, were right.

Without `GROUP BY`, a node without values counts as 0. So `HAVING (COUNT(?x) < $min)` now reports it, as SPARQL defines it. pySHACL 0.40.2 does not report that node.

Two more features had the same fault, and violations could be missed there too:

- A SPARQL target type with a parameter in `HAVING` found no focus nodes, so whole shapes were not checked.
- A SPARQL rule with `$this` in the `HAVING` of a subquery that also returns `$this` added nothing, so inferred statements were missing.

**SHACL rules, target types and functions in SPARQL could also give wrong answers without an error, if a subquery uses `$this`, a parameter or an argument without returning it. Run such rules again and validate again.** It also happened without counting. The variable had no value in the subquery:

| Feature | Wrong | Missing |
| --- | --- | --- |
| Rule, with `$this` in the subquery | Statements for nodes to which the rule does not apply, and wrong values: a count was the count over all nodes | No statements, for example after `FILTER (?s != $this)` |
| Target type, with a parameter in the subquery | Too many focus nodes, for example with `NOT EXISTS` | No focus nodes, so the whole shape was not checked |
| Function, with an argument in the subquery | A wrong value, such as `true` for every node | No value, or `false` |

**`MINUS` with a subquery removed too much in rules, target types and functions. Rules added too few statements, target types found too few focus nodes, and functions gave a wrong value, so that `sh:expression` could report violations that do not exist.** All results were lost as soon as the subquery found something, also if the two sides have no variable in common. Every earlier version has this fault. An example is `$this ex:p ?x MINUS { SELECT ?y WHERE { $this ex:q ?y } }`. Now such a `MINUS` removes nothing, as SPARQL says. Constraints refuse `MINUS`, as before.

**A target query that returned rows without a value for `?this` stopped the whole validation with a `ValueError`.** Now such a row is left out, and the other rows still give focus nodes. A target query that returns `?this` but can never give it a value, for example because of a misspelled name, finds no nodes. The log `rdflib_turbo.shacl` gets a warning that names the shape, and the rest is validated. A target query that does not return `?this` is still an error, because SHACL requires it.

Now `$this`, a parameter of a target type and an argument of a function have their value in every subquery. Every other variable that a subquery does not return is still its own. For example, this rule gave every node the number of values of all nodes together:

```sparql
CONSTRUCT { $this ex:count ?n }
WHERE { { SELECT (COUNT(?x) AS ?n) WHERE { $this ex:p ?x } } }
```

**A function in JavaScript that returns `true` counted as false.** With `pyshacl_turbo.validate(..., advanced=True, js=True)`, a function with `sh:returnType xsd:boolean` gave `"True"^^xsd:boolean` to the query that called it, and that is no boolean in RDF. So `FILTER(ex:tooLong(?name))` found nothing and the data conformed. It is `true` now. Check that data again if your shapes call functions in JavaScript.

| A function in JavaScript | Before | Now |
| --- | --- | --- |
| returns `true` or `false`, `sh:returnType xsd:boolean` | `"True"` or `"False"`, an error in a filter | `true` or `false` |
| returns 0.0000001 as an `xsd:decimal` | `"1e-07"`, an error in a filter | `0.0000001` |

pySHACL 0.40.2 gives the same results in filters, except that it takes `NaN` for true, and also an infinite number from a function without `sh:returnType` or with `xsd:decimal`. [SHACL-JS](https://www.w3.org/TR/shacl-js/#syntax-and-semantics-of-javascript-based-functions) gives such a function no result, because the number is no decimal. pySHACL reports the value itself as `"True"`, and for `sh:expression` with such a function it reports a violation although the function returned `true`.

**Targets that call a function in JavaScript were empty.** The query of `sh:target`, or of a target type, could not call such a function, whatever it returned. The shape then had no focus nodes, so data that violates it passed without a warning. The rows of the query are the focus nodes now, and an error in the function stops validation. Check that data again if a target of your shapes calls a function in JavaScript.

## Closures no longer copy the bugs of owlrl

`infer` copied results of owlrl 7.6.2 that contradict owlrl's own code or documentation. They are right now, also for owlrl-turbo and for pyshacl-turbo with `inference`:

| Data | Before, and in owlrl | Now |
| --- | --- | --- |
| the last member of an `owl:AllDifferent` or `owl:AllDisjointProperties` list | its contradictions are not found | found |
| valid literals such as `"INF"^^xsd:double` or an empty `xsd:normalizedString` | reported as invalid | valid |
| invalid literals such as `"1_0"^^xsd:integer` | accepted | reported |
| `owl:complementOf` | the message names the class as the element | names the element |
| `xsd:NMTOKEN` | a subclass of `xsd:Name` | of `xsd:token` |
| container axioms | stop at the first gap in `rdf:_1`, `rdf:_2`, ... | reach the largest number, up to 100,000 |

A graph can therefore get an error that it did not have, or lose a wrong one. `inf`, `-inf` and `nan` stay valid as `xsd:double` and `xsd:float`, because RDFLib writes `INF` and `NaN` that way. In a graph that RDFLib has read, some invalid literals are not reported, because RDFLib has already replaced their text by a valid one: `"!"^^xsd:base64Binary` by an empty text, `"junk"^^xsd:boolean` by `false` and `"1_0"^^xsd:integer` by `10`. When a graph uses a container number above 100,000, the container axioms describe only the numbers that it uses. ADR 0095 has all differences.

## Corrections in writing graphs

**Turtle, long Turtle and N3 written by versions up to 0.2.52 can contain too many statements.** It happens at random, depending on the generated names of the blank nodes, when a list hangs below a blank node that is used twice, is part of a circle of blank nodes, or shares its cells. RDFLib 7.6.0 has the same fault. For example, `:s :p _:o . :t :p _:o . _:o :q [ :r ( :a :b :c ) ] .` was wrong in about one of three attempts. TriG, N-Triples, N-Quads and `xml` were not affected.

**JSON-LD and `pretty-xml` had similar faults, also in RDFLib 7.6.0.** JSON-LD repeated a list for every node that mentions it, and left out blank nodes that only mention each other. `pretty-xml` lost the statements of a blank node that is used twice more than three levels deep, and the literals in lists. SHACL reports can contain all of this. A JSON-LD document of a `Dataset` could also turn its default graph into a graph without a name.

If you have such files, write them again. Output that was correct stays the same. JSON-LD of about 100,000 statements is 15 to 30% faster to write, and `pretty-xml` 30 to 60% slower, because it now checks each list and writes what it left out. Turtle and N3 take about 5% more work.

The same versions wrote `"1"^^xsd:boolean` as the integer `1` in Turtle, TriG and N3, and `"1."^^xsd:decimal` and `""^^xsd:boolean` as text that cannot be read, as well as strings of several lines that end with a backslash and a quote. RDFLib writes such a string in the same invalid way, but its own reader accepts it. JSON-LD with the doubles `INF` and `NaN` could not be read back. All these values now keep their text and datatype.

## Corrections in SHACL validation

**SHACL reports follow the specification in five places where they, like pySHACL 0.40.2, did not.** The message of a constraint component, and a `?message` that a query gives, now reach the report instead of a general text or the declared message. A `?message` of the query replaces the declared text (SHACL 1.0, section 5.3.2): with `sh:message "Error: {?message}"` and `SELECT $this ("q" AS ?message)` the result was "Error: q" and is now "q". The same happens if a query returns ordinary data in a variable that is called `?message`. A blank node no longer passes `sh:minLength 0`. A constraint query that cannot be parsed is a validation failure and no longer another error, so `pyshacl_turbo.validate` returns it and `compile_shapes` raises `ValidationFailure`, instead of `ValueError`. `ValidationFailure` is a `RuntimeError`, so `except ValueError` around `compile_shapes` no longer catches this case. A constraint whose component has no validator for that kind of shape is ignored instead of raising `NotImplementedError`. When shapes are compiled, the log `rdflib_turbo.shacl` gets a warning for each such shape and component; Python shows it on stderr unless you configure logging. The report does not change.

**A constraint component can have several validators.** Newer versions of the DASH vocabulary declare validators in SPARQL and also in JavaScript, so a shapes graph that included such a version was refused with "has multiple sh:validator values" or "has multiple sh:propertyValidator values". The version that pySHACL 0.40.2 contains has only the ones in SPARQL and already worked. SHACL 1.0, section 6.2.3, says to use one of them. That is now the one in SPARQL. If there are several in SPARQL, it is always the same one.

**JavaScript in a shapes graph only has an effect where a shape uses it.** One unused declaration, as in newer versions of DASH, made `pyshacl_turbo.validate` several times slower. If you write rules or components with JavaScript, one result changes: a component with a validator in JavaScript for one kind of shape and an ASK query in `sh:validator` now uses that query, where the constraint was lost before. For a component that has validators in both languages it depends on the options whether validation always gives exactly one result:

| Options | With pyshacl-turbo 0.10.47 and older |
| --- | --- |
| `js=False`, no other JavaScript in use, nothing in Python registered | Yes |
| `js=True`, a registered Python function, target type or component, or other JavaScript in use | Not always: `ConstraintLoadError` or the same result twice is possible, until pyshacl-turbo is corrected as well |

A component can also have a validator in SPARQL for one kind of shape and only one in JavaScript for the other. That constraint was lost without a message. With `js=False` it is now ignored with a warning in the log `rdflib_turbo.shacl`. With `js=True`, pyshacl-turbo 0.10.47 and older raises `NotImplementedError`, because it cannot run that validator.

**A shape can refer to a property shape that is not in the shapes graph.** One `sh:property` with such a name, as newer versions of DASH have for a term of the TOSH vocabulary, used to make all shapes unusable with "without sh:path". Now the other shapes work. The log `rdflib_turbo.shacl` gets a warning that names the shape and the missing name, and validation still raises `ValueError` if a node has to be checked with that shape. A property shape that the graph does describe, but without `sh:path`, is refused as before.

Native exact-term RDF Dataset with parsing, serialization, SELECT/ASK/CONSTRUCT/DESCRIBE, atomic inference and explicit RDFLib conversion. Twenty-five platform wheels cover CPython 3.11 through 3.15, with a separate native wheel for each interpreter and platform.

The dataset runtime is shared with [owlrl-turbo](https://github.com/legra-ai/owlrl-turbo) and supports borrowed native SHACL validation through [pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo). Default-graph inference journals additions instead of cloning all six indexes, and retains only distinct new statements per round. Failure atomicity, graph destinations and exact term identity are preserved. An opt-in phase heap profiler and a required native allocation budget accompany the installed-wheel pipeline benchmarks.

This is a limited alpha API, not a complete drop-in replacement. See the README and ADRs for scope, intentional reference differences and remaining work. No performance claim is made.

Describes pyshacl-turbo, rdflib-turbo and owlrl-turbo only as companion turbo
projects. They are independent of the Legra platform. Reuse of public legra-ai
repositories does not imply platform membership.
