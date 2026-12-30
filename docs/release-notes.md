Functional alpha of rdflib-turbo.

## Updates could delete or change too many statements

**Check your data if you use `DELETE` or `INSERT` with `GRAPH ?g` and choose the graph in a nested group. Earlier versions changed every named graph, without a message.** For example:

```sparql
DELETE { GRAPH ?g { ?s ?p ?o } }
WHERE { GRAPH ?g { ?s ?p ?o } { BIND(<urn:my-graph> AS ?g) } }
```

This deleted the statements of all named graphs. Now it deletes only those of `<urn:my-graph>`, and nothing if there is no such graph, as in RDFLib. The same goes for `{ SELECT ?g { BIND(<urn:my-graph> AS ?g) } }`, for `INSERT`, and with `WITH` or `USING`. Other variables had the same fault: a nested group that gives `?s` another value than the rows around it did not leave out those rows. The fault is in every version tried from 0.2.1 to 0.2.77.

If you can't upgrade yet, choose the graph in one of these ways, which work in earlier versions too:

- `GRAPH ?g { ?s ?p ?o } VALUES ?g { <urn:my-graph> }`
- `GRAPH ?g { ?s ?p ?o } FILTER(?g = <urn:my-graph>)`
- `BIND(<urn:my-graph> AS ?g) GRAPH ?g { ?s ?p ?o }`, with the `BIND` first
- `GRAPH ?g { ?s ?p ?o } { SELECT ?g { GRAPH ?g { <urn:a> ?q ?x } } }`, where the graph comes from the data

**Queries with such a nested group now give fewer rows, and the right ones. This differs from RDFLib's queries.** It does not need `GRAPH`:

```sparql
SELECT * { ?s :p ?x { BIND(:zz AS ?s) } }
```

This returned every row with `:p`, although `?s` was never `:zz`. RDFLib 7.6 still returns them all. Now there are none. With `SELECT ?g ?s { GRAPH ?g { ?s ?p ?o } { BIND(<urn:my-graph> AS ?g) } }` you get the rows of `<urn:my-graph>` instead of those of all named graphs. By SPARQL 1.1 (section 18.5) two rows join only if they have the same value for every variable they share. RDFLib's updates follow that already and leave the other graphs alone. `sh:sparql` constraints in SHACL shapes gave the right result already.

**An update with such a group inside `OPTIONAL` or `MINUS` can now change more.** Rows that the group matched by mistake no longer count as a match. For example, this update deletes the statements for which the `OPTIONAL` finds nothing:

```sparql
DELETE { ?y :p ?x }
WHERE { ?y :p ?x
        OPTIONAL { ?y :p ?x { ?y :q ?w BIND(?y AS ?x) } BIND(1 AS ?hit) }
        FILTER(!BOUND(?hit)) }
```

It used to delete nothing if every `?y` has a `:q`. Now it deletes every `?y :p ?x` where `?x` is not `?y`, as SPARQL 1.1 says. RDFLib 7.6 still deletes nothing here, because it loses the value of `?y` in the `BIND`.

**A `MINUS` inside `OPTIONAL` with such a group now finds all its rows.** For example:

```sparql
SELECT * { ?y :p ?x OPTIONAL { ?v :p ?w MINUS { ?y :p ?v { BIND(:a AS ?y) } } } }
```

The `MINUS` is about `:a`, but it only looked at the `?y` of the row before `OPTIONAL`. So it removed too little if that was another node, as RDFLib 7.6 still does. Now it reads its right side once, without the row before `OPTIONAL`, as SPARQL 1.1 says (section 18.5). This only applies if the `MINUS` contains a group with `BIND`, `GROUP BY` or `SERVICE` beside a pattern, and no `initBindings` are used.

**Such a query can become much slower: with one row before `OPTIONAL`, from less than a millisecond to about a second for every million statements on the right of `MINUS`.** The fast answer could be wrong. If you know the value, write it in the pattern, or give it a new name with `VALUES` first. Both are fast and right, in earlier versions too:

- `MINUS { :a :p ?v }`
- `MINUS { VALUES ?z { :a } ?z :p ?v }`

In a subquery that uses a variable of the outer row without returning it, `MINUS` works as before.

**An update no longer changes rows that a nested group rejects without the values around it.** For example:

```sparql
DELETE { ?y :p ?x } WHERE { ?y :p ?x { BIND(COALESCE(?none, :c) AS ?y) } }
```

This deleted every `:p`. Now it deletes only those of `:c`, as SPARQL 1.1 and RDFLib do. The same goes for a group with only a filter: `{ FILTER(BOUND(?y)) }` deleted everything too. By the standard `?y` has no value inside the inner braces, so the group finds nothing, and now nothing is deleted. In earlier versions, write both without the inner braces, and with a new name after `BIND`:

- `?y :p ?x BIND(COALESCE(?none, :c) AS ?v) FILTER(sameTerm(?y, ?v))`
- `?y :p ?x FILTER(BOUND(?y))`, if you mean the outer `?y`; this deletes every `:p`

An update with such a group looks up its rows twice, so that part can take up to about twice as long. If the group has nothing but an `OPTIONAL`, it is read once in full, even if there is only one row outside it: 2 milliseconds instead of 0.4 for 10,000 nodes.

**This is about updates. A `SELECT` with the same `WHERE` still shows all those rows, as in RDFLib.** So you can try the `WHERE` of an update as a `SELECT` first. In rdflib-turbo the `SELECT` shows at least what the update touches; in RDFLib it can show less. There is one exception: if a nested `COUNT` counts fewer rows in the update, a condition such as `FILTER(?n = 1)` can be true only there.

**Not repaired yet: an update can still change too little.** `{ FILTER(!BOUND(?y)) }` should delete every `:p` in the example, as in RDFLib, but it deletes nothing. If you mean every row, leave the group out. Inside `OPTIONAL`, `MINUS` and `EXISTS` a group that uses a variable from outside its braces works as before, so an update can change too much or too little there. So does a group with a `MINUS` inside a `COUNT` or another aggregate, unless the sides of that `MINUS` share a variable that always has a value. The same goes for a group with `UUID`, `STRUUID`, `RAND`, `BNODE`, `SAMPLE`, `GROUP_CONCAT` or a function that you registered yourself. A variable that has a value from `initBindings` is no problem: `{ BIND(?target AS ?g) }` works with `initBindings={"target": ...}`.

**Not repaired yet: seven forms of an update that delete too much. With `GRAPH ?g { ... OPTIONAL { ... } }` they can now delete more than before, so check them before you upgrade.** Earlier versions have the same fault, but could lose rows of such a pattern, and then it did not show. RDFLib keeps these statements. Use the form on the right. Except for the last two, it works in earlier versions too:

| Deletes too much | Write instead |
| --- | --- |
| `?s ?p ?o { BIND(COALESCE(?o, :c) AS ?x) }`, with `?x` in the `DELETE` | The group first: `{ BIND(COALESCE(?o, :c) AS ?x) } ?s ?p ?o` |
| `MINUS { ?o :q ?y { BIND(COALESCE(?o, :b) AS ?s) } }` | The group first: `MINUS { { BIND(COALESCE(?o, :b) AS ?s) } ?o :q ?y }` |
| `MINUS { VALUES ?s { :b } OPTIONAL { ?s :no ?z } }` | `BIND` instead of `VALUES`: `MINUS { BIND(:b AS ?s) OPTIONAL { ?s :no ?z } }`. Or a filter without `MINUS`: `FILTER(?s NOT IN (:b))` |
| `{ VALUES ?y { :b } GRAPH ?g { OPTIONAL { ?y ?p ?x } } }` | `VALUES` last in the group: `{ GRAPH ?g { OPTIONAL { ?y ?p ?x } } VALUES ?y { :b } }` |
| `MINUS { VALUES ?o { :b } { SELECT ?y { ?y :q ?o } } }` | A name of its own in the subquery: `{ SELECT ?y { ?y :q ?v } }` |
| `{ OPTIONAL { ?o :p ?z } { OPTIONAL { ?s :q ?o } } }` | Two groups side by side: `{ OPTIONAL { ?o :p ?z } } { OPTIONAL { ?s :q ?o } }` |
| `{ SELECT (COUNT(*) AS ?n) { ?a :p ?b { ?a :p ?w MINUS { ?b :q ?z } } } } FILTER(?n = 0)` | The group first: `{ SELECT (COUNT(*) AS ?n) { { ?a :p ?w MINUS { ?b :q ?z } } ?a :p ?b } } FILTER(?n = 0)` |

The last form goes for every aggregate, and for `FILTER EXISTS` instead of `MINUS` too. If groups are nested more than once, put the inner one first at each level. With `GRAPH ?g` the form on the right needs this version.

**One update of the last form was right by luck, and now adds statements it shouldn't:**

```sparql
INSERT { ?y :new ?x }
WHERE {
  GRAPH ?g { ?y :p ?x }
  { SELECT (COUNT(*) AS ?n) {
      GRAPH ?g { ?y :p ?x }
      { GRAPH ?g { ?y :p ?w BIND(:g2 AS ?g) } MINUS { ?x :q ?z } }
  } }
  FILTER(?n = 0)
}
```

Take the default graph `:a :q :b`, `:g1 { :c :p :c }` and `:g2 { :c :p :a }`. The count should be 1, so nothing should be added, as in RDFLib. The `MINUS` wrongly removes the one right row. Earlier versions also counted a wrong row from `:g1`, so the count was still 1. That row is gone now, so the count is 0, and the update adds two statements. With the group first it is right.

Don't just remove the braces around a `BIND`: it then uses the outer value, and that deletes the statements in RDFLib too.

**One form can now change too little:** `VALUES` before an `OPTIONAL` in a subquery. `DELETE { ?s :p ?o } WHERE { ?s :p ?o { SELECT * { VALUES ?x { :k } OPTIONAL { ?x :no ?s } } } }` should delete every `:p` if `:k` has no `:no`. It now deletes nothing if another node has a `:no`. Write `BIND(:k AS ?x)` instead of the `VALUES`. Without the `SELECT` it is right.

**Not repaired yet: a group inside `OPTIONAL` that gives a value to a variable from before the `OPTIONAL`.** This update deletes too much, as in 0.2.77:

```sparql
DELETE { ?y :p ?w }
WHERE { ?y :r ?x OPTIONAL { ?w :p ?v { BIND(:zz AS ?x) } } }
```

If no `?x` is `:zz`, it should delete nothing, as in RDFLib. The same goes for a group in an `OPTIONAL` inside another one. A group that gives a value to a variable of the pattern beside it, such as `?w` here, is right. Compare the value outside the `OPTIONAL` instead, which is right in 0.2.77 too: `?y :r ?x OPTIONAL { ?w :p ?v } FILTER(sameTerm(?x, :zz))`.

**Not repaired yet: a subquery that uses a variable of the pattern beside it without returning it, often in `MINUS` or `OPTIONAL`.** For example, with the data `:a :p :b . :a :q :g1 .`:

```sparql
DELETE { ?y ?r ?x } WHERE { ?y ?r ?x MINUS { ?y :q ?x { SELECT ?g { ?y :p ?x } } } }
```

By the standard the subquery has its own `?y` and `?x`, so the `MINUS` keeps `:a :q :g1`. It is deleted, as in 0.2.77. Give the variables that the subquery does not return names of their own: `{ SELECT ?g { ?y2 :p ?x2 } }`. That is right in 0.2.77 too. Do not return `?y` and `?x` instead: that is another question, and then deleting `:a :q :g1` is right. Without the `MINUS`, as in `?y :q ?x { SELECT ?g { ?y :p ?x } }`, an update deletes too little.

With `initBindings` the standard says nothing, so RDFLib decides. If a nested `BIND` gives another value than `initBindings`, a query keeps the row and the given value, as before, and an update changes nothing. One exception: inside `OPTIONAL`, if the group also uses variables without an initial value, an update keeps the row too, as before. Inside `MINUS`, queries and updates with `initBindings` answer as before, like RDFLib's queries.

## GRAPH ?g reads one graph at a time

**Queries and updates with `GRAPH ?g { ... }` could read the wrong graphs, and updates could delete or add the wrong statements.** This affects every earlier version. The most common form has a subquery that doesn't return `?g`. It read all named graphs instead of the one of its group:

```sparql
# Data: :g1 { :a :q 1 } and :g2 { :a :p 2 }
DELETE { GRAPH ?g { ?v :q ?z } }
WHERE { GRAPH ?g { ?v :q ?z { SELECT ?v { ?v :p ?x } } } }
# Before: deletes the statement in :g1. Now: deletes nothing, because no graph has both.
```

The group is now evaluated for one named graph at a time, as SPARQL 1.1 says and as RDFLib does. The rows can change if the braces of `GRAPH ?g` contain:

- a subquery that doesn't return `?g`, above all with `DISTINCT`, `LIMIT`, `OFFSET` or an aggregate;
- `MINUS`. It could also keep statements that had to be deleted;
- `?g` itself, in a pattern, `FILTER`, `BIND` or `OPTIONAL`. For example, `GRAPH ?g { OPTIONAL { ?o :p ?g } }` could give a row, and so delete, where it now gives none;
- an ordinary `OPTIONAL`, in a `Graph` or dataset. `GRAPH ?g { ?s :p ?o OPTIONAL { ?s :q ?x } }` left out a row if only another graph has `?s :q ?x`, so queries showed too little and updates changed too little. The same goes for `FILTER NOT EXISTS` if a pattern before `GRAPH ?g` gives `?g` its value. A `Store` was right;
- no pattern that every row needs, but only `VALUES`, `BIND`, another `GRAPH` or `{} MINUS { ... }`.

Two answers for a subquery with `GROUP BY` differ from RDFLib, because SPARQL 1.1 is clear there:

- It finds no row in the graph, as in `{ SELECT ?v { ?v :p ?x } GROUP BY ?v }` for a graph without `:p`. Then there is no group, and nothing is deleted. RDFLib 7.6 makes one group and deletes.
- It finds rows, but the variable of `GROUP BY` has no value in them, as in `{ SELECT ?v { ?w :p ?x } GROUP BY ?v }`. Then there is one group, which fits every row. RDFLib 7.6 gives no row that fits. So an update can delete or insert more than in RDFLib, and inside `GRAPH ?g` also more than in earlier versions.

What to do: if you ran an update with such a group, check the graphs that it changed.

**A subquery with `COUNT` or `LIMIT`, or a group with only `VALUES`, now runs once for each named graph.** `GRAPH ?g { SELECT (COUNT(*) AS ?n) { ?s :p ?o } }` gives a row for each graph, where it gave one row for all graphs together. So it takes longer with thousands of graphs: about 30 to 90 milliseconds for 5,000 graphs, instead of about 1. If you know the graph, name it: `GRAPH <x> { ... }`, or `VALUES ?g { <x> } GRAPH ?g { ... }`. Then only that graph is read.

Look for this form in your queries, because its result changes: `?g` has no value inside the braces.

```sparql
# Gave the rows of <http://example/g1> before, gives no rows now:
SELECT * { GRAPH ?g { ?s ?p ?o FILTER(?g = <http://example/g1>) } }

# Write the filter after the closing brace. It reads only that graph:
SELECT * { GRAPH ?g { ?s ?p ?o } FILTER(?g = <http://example/g1>) }
```

In the same way, `BIND(?g AS ?name)` inside the braces gives no value. `GRAPH <x> { ... }` has no rows if the dataset has no graph `<x>`, also with only `VALUES` or a `COUNT` in it. `FROM NAMED <x>` written twice no longer gives each row twice.

## Functions registered with RDFLib are called

**Queries with a function of your own lost rows without a message.** `FILTER(:twice(?v) > 2)`, with `:twice` registered through RDFLib's `register_custom_function`, gave no rows, and `BIND` gave no value. Queries, updates and prepared queries now call these functions, including `raw=True` and `CUSTOM_EVALS`.

**SHACL shapes with such a function missed violations.** With `FILTER(:f($this))` in `sh:sparql`, a target or a rule, the call was an error without a message, so the shape found nothing. An ASK validator reported violations that did not exist. All SPARQL in shapes now calls the functions, as in pySHACL. Validate again if your shapes call a function that you register with RDFLib.

A function that doesn't exist, in SPARQL of a shape, now gives an `UnknownFunctionWarning` with its name. A function of `ShapesGraph.add_shacl_function` is one for `sh:expression` and rules only, as in pySHACL. SPARQL could call it if an expression in the same shapes graph used it too. Now that call is an error, which can turn a result around: a shape can miss violations, or report ones that do not exist. If SPARQL in your shapes calls such a function, register it with RDFLib and validate again.

Let such a function return an RDF term: `return Literal(2)`, not `return 2`. A Python value becomes a `Literal`, with a `RegisteredFunctionWarning`, while RDFLib puts the value itself in the row. The README has [all differences](https://github.com/legra-ai/rdflib-turbo#functions-of-your-own-in-sparql).

## Corrections in SHACL

**A rule that says something about a literal could leave validation with "conforms" where there are violations.** Example: a rule on the values of `ex:p` adds `$this a ex:Known`, and `ex:a ex:p "x"` is in the data. pySHACL then takes `"x"` as an `ex:Known`, so a shape with `sh:targetClass ex:Known` checks it, and a later rule for that class runs for it. With a `sh:SPARQLRule` this fact was lost without a message; a `sh:TripleRule` or `sh:JSRule` stopped with a `ValueError`. Later rules and validation now use such facts, for every kind of rule.

Validate your data again if all of this is true:

- the shapes have rules in SPARQL, and you validate with `advanced=True` or use `shacl_rules`;
- such a rule gives statements about values that can be literals;
- another rule or a shape uses these statements.

All earlier versions of pyshacl-turbo have this fault. RDF has no literals as subjects, so your graph with `inplace=True` and the result of `shacl_rules` don't get these facts. A warning in the log `rdflib_turbo.shacl` says so, once for each rule. Functions and rules in JavaScript or Python get the data without them; one warning for each validation says so. Unlike with pySHACL, they also don't see what inference says about literals, such as `"x" a rdfs:Resource`; that gives no warning.

**A `sh:SPARQLTargetType` with `REGEX` or `REPLACE` found no nodes.** So its shapes checked nothing, and the data conformed. Validate again if you declare such a target type.

**`sh:class` accepted literals after inference, so violations were missed.** `rdfs:range` says that every value of a property is an instance of a class. With `inference="rdfs"`, `"owlrl"` or `"both"`, the text `"x"` in `ex:a ex:p "x"` then became an instance of the range of `ex:p`, and `sh:class` was satisfied. By the SHACL standard (section 4.1.1) a literal never satisfies `sh:class`, and pySHACL reports it too. Inside `sh:not`, `sh:xone` or `sh:qualifiedMaxCount` it was the other way around: violations were reported that did not exist.

Validate your data again if all of this is true:

- you validated with inference, or the inferred facts were already in the graph;
- the data was a `Graph` or `Dataset` of rdflib-turbo. Text and files were not affected;
- the shapes use `sh:class`, directly or in a shape they refer to, for a property that can have literals as values.

All earlier versions of pyshacl-turbo with rdflib-turbo have this fault. A literal can still be a target of `sh:targetClass`, as in pySHACL.

## Corrections in SPARQL

**An update could delete data because of a path with `*` or `?`.** `:absent :p* ?z` found nothing if the graph doesn't have `:absent`. SPARQL 1.1 (section 18.4) and RDFLib give one row, with `:absent` itself, because a path of length zero needs no statement. So a condition that should never be true was always true. This update must delete nothing, but it deleted every statement of `:list`:

```sparql
DELETE { :list :entry ?e } WHERE { :list :entry ?e FILTER NOT EXISTS { :absent :p* ?z } }
```

The same happened with `MINUS`, and with `OPTIONAL` and `!BOUND`. Queries missed rows in the same way. All earlier versions of rdflib-turbo have this fault, with `:p*`, `:p?` and paths such as `(:p|:q)*` and `^:p*`, if one end is a term of the query, a value of `initBindings`, or in `EXISTS` a value of the row outside, and the graph doesn't have that node. Check data that you changed with such an update.

In SHACL, `$this :p* ?value` in the SPARQL of a shape now finds a target node that is not in the data too. Validate again if your shapes do that.

**An update of a `Store` could delete or insert too much, if its condition has a subquery.** Check your data if you use `Store.update`, or `update` in a transaction of a `Store`, with `SELECT` inside `EXISTS` or `NOT EXISTS`. Example:

```sparql
DELETE { ?s :owner ?o }
WHERE { ?s :owner ?o FILTER EXISTS { SELECT ?x { ?x :left ?o } } }
```

This should delete the owners who left. The subquery uses `?o` but does not return it, so it looked for any `?x` that left anything. If there was one, the update deleted every owner. With `NOT EXISTS` it could delete too little, and `Store.query` returned the wrong rows. Now such a subquery uses the value of the row outside, as SPARQL 1.1 says (section 18.6) and RDFLib does. `query` and `update` of `Graph`, `Dataset` and `StoreDataset` were right already, with one exception below. The fault is in every version tried, from 0.2.1 to 0.2.79.

If you can't upgrade yet:

- return the variable from the subquery too: `EXISTS { SELECT ?x ?o { ?x :left ?o } }`. With `GROUP BY`, add it there as well;
- or first run the `WHERE` as a `SELECT` with `Graph.query` on the same data, and look at the rows. `Store.query` has the same fault as the update, so it can't show this. If the subquery has a condition on the variable, such as `FILTER(?o = 1)`, or a `MINUS`, `Graph.query` can show other rows, because it follows RDFLib there.

**Not repaired yet: an update of a `Graph` or `Dataset` can still delete too much with an `EXISTS` inside such a subquery**, as in `?s :p ?o . ?s :q ?m FILTER EXISTS { SELECT ?o { ?s :p ?o FILTER EXISTS { ?x :r ?m } } }`, where the inner `EXISTS` doesn't get the value of `?m`; write its pattern in the subquery itself, `SELECT ?o { ?s :p ?o . ?x :r ?m }`.

**SHACL shapes with such a subquery missed violations, or reported ones that did not exist.** This constraint should report everything whose owner is in no register:

```sparql
SELECT $this WHERE {
  $this :owner ?o
  FILTER NOT EXISTS { SELECT $this ?x { ?x a :Register . ?x :lists ?o } }
}
```

One listed owner was enough to hide every violation. With `EXISTS` instead, the shape reported too many. Targets and rules had the same fault, a target also for `?this`. Validate again if the SPARQL in your shapes has a `SELECT` inside `EXISTS` or `NOT EXISTS` that uses a variable from outside without returning it. All versions of pyshacl-turbo from 0.10.34 to 0.10.55 have this fault. It is repaired in rdflib-turbo, so upgrade that. `$this` in a constraint or rule always had its value.

**What a condition in such a subquery sees.** In `EXISTS { SELECT ?x { ?x :q ?o FILTER(?o = 1) } }` the subquery does not return `?o`.

- A `Store` follows SPARQL 1.1 here, so the condition compares the value from outside.
- `query` and `update` of `Graph`, `Dataset` and `StoreDataset` follow RDFLib, as before: `?o` has no value in the condition, so the subquery finds nothing.
- SHACL shapes follow pySHACL, which does the same as RDFLib. Before, the condition saw what the pattern found. Return `?o` from the subquery if a condition in it needs the value.

**`EXISTS` or `NOT EXISTS` inside braces used values from outside them, in a `Store` and in SHACL.** An update of a `Store` could delete too much, and a shape could hide a violation or report a false one. Example: `?x :s ?k . ?y :q ?k . { ?z :q ?k . FILTER NOT EXISTS { ?w :t ?y } }`. The braces do not give `?y` a value, so any `?w :t` makes the condition false (SPARQL 1.1, section 18.5). It only looked for the `?y` of the row outside. This happened if the braces share a variable with the patterns before them. Validate such shapes again. pySHACL has the same fault, so its results can now differ from ours. `query` and `update` of `Graph` and `Dataset` do as before, so there such an update can still change too much. If the condition must see `?y`, put it outside the braces. A constraint can become much slower if the braces may give such a variable a value themselves, because they then run on their own for each focus node. The time grows with the square of the number of focus nodes. This one takes almost 4 seconds for 2,000 focus nodes instead of 0.1, and almost two minutes for 10,000 instead of 0.6 seconds:

```sparql
{ { ?z :r ?k } UNION { ?y :none ?k } FILTER NOT EXISTS { ?z :u ?y } }
```

Write the condition in each branch, with a new name where the branch gives `?y` no value. That means the same, and is as fast as before:

```sparql
{ { ?z :r ?k FILTER NOT EXISTS { ?z :u ?v } } UNION { ?y :none ?k FILTER NOT EXISTS { ?z :u ?y } } }
```

The same goes for a condition in only one branch, if another branch gives the variable a value. This also takes almost 4 seconds for 2,000 focus nodes instead of 0.1, and grows in the same way:

```sparql
{ { ?z :r ?k FILTER NOT EXISTS { ?z :u ?y } } UNION { ?y :none ?k } }
```

`?y` has no value in the first branch, so use a new name there: `FILTER NOT EXISTS { ?z :u ?v }`.

**SPARQL queries and SHACL shapes that compare booleans gave wrong results in earlier versions.** `true > false` was an error, so `FILTER(?v > false)` found nothing, and SHACL constraints with such a filter reported no violation. `sh:minInclusive`, `sh:maxExclusive`, `sh:lessThan` and the like reported violations that did not exist. `false` is now smaller than `true`, as in SPARQL 1.1 and RDFLib. Validate again if your shapes compare booleans.

**SHACL shapes that add a duration to a date could miss violations.** In the SPARQL of a shape, `?end > ?start + "P1M"^^xsd:yearMonthDuration` could be an error for a valid date, `dateTime` or time, and then the data conformed. It depended on the names of the variables. Queries with `Graph.query` were not affected. Validate again if your shapes calculate with dates.

**`ORDER BY`, `MIN` and `MAX` over values of several types are now reliable.** Numbers mixed with strings of digits could stop the query with a `PanicException`. Values of different types follow each other by the name of their type, as in RDFLib: booleans, dates, numbers, strings and so on. A comparison with `NaN` is now false instead of an error.

**SPARQL calculates with large numbers.** Integers beyond 64 bits and long decimals can be compared with other numbers, added, subtracted, multiplied, divided, summed, averaged and sorted. Not right yet: `=`, `!=`, `IN` and `NOT IN` between a large number and a text or boolean give an error, so `FILTER(?v != "a")` leaves out large numbers. `ABS(-9223372036854775808)` is an error too, and so are `CEIL`, `FLOOR` and `ROUND` of a decimal at the edge of the fixed-size type, such as 170141183460469231731.5.

**`MIN`, `MAX`, `SAMPLE` and `DISTINCT` keep the exact terms.** `MIN`, `MAX` and `SAMPLE` return the value as it is in the data, so `"1"^^xsd:long` stays `xsd:long`. `SUM(DISTINCT ...)` and `AVG(DISTINCT ...)` leave out equal terms, no longer equal values: `"1"^^xsd:long` and `"01"^^xsd:integer` both count. `ORDER BY` puts texts without a language first and then sorts by language: a list with labels in several languages can get another order. `xsd:integer(" 1 ")` is 1, and `=` works for two values of `xsd:token`, `xsd:normalizedString` or `xsd:language`.

**`GROUP_CONCAT` gave no value at all if one of the values was a number, a date, an IRI or missing.** It now joins the texts of all values and leaves out missing ones, as RDFLib does: 1, "b" and an unbound variable give `1 b`. The result no longer has a language if all texts have the same one, as in RDFLib and the W3C tests.

**One missing value no longer makes `SUM`, `AVG`, `MIN` and `MAX` give nothing.** They leave it out, as RDFLib does. This happened often with `OPTIONAL`. A value of the wrong type still gives no result: the average of 1, "a" and 3 is unbound, as the W3C tests want, where RDFLib gives 2. By the standard a missing value is an error too; section 17.6 allows a value instead.

**Three smaller SPARQL corrections.** A text with a language is true as a condition, so `FILTER(?label)` keeps `"a"@en`, as in SPARQL 1.1 and RDFLib. The draft of SPARQL 1.2 makes this an error. `?x IN ()` is false and `?x NOT IN ()` true for IRIs and dates too. `<urn:a> <= <urn:a>` is an error like every other comparison of IRIs, so a filter no longer keeps such rows.

**`IRI`, `BNODE`, `STRDT`, `STRLANG`, `MD5`, the `SHA` functions and `LANGMATCHES` accept more types.** They gave nothing for a number, a date or a text with a language, for `STRDT("a", "http://a/type")` and `STRLANG("a", "nl"@en)`, and for `IRI("abc")` without a `BASE`. RDFLib returns a value for these, and so does rdflib-turbo now. The SPARQL standard has an error there, so other engines may give nothing. Where a W3C test demands the error there is still no value: `STRDT` of a number, a date or a text with a language, and `STRLANG("a", "")`.

**Prepared queries with functions, paths and aggregates work.** `graph.query(prepareQuery(...))` raised `NotImplementedError` or `TypeError` for paths, `STR`, `REGEX`, `IN`, `COUNT`, `GROUP BY` and other parts that the native engine cannot take from a prepared query yet. RDFLib's evaluator now runs these on our graph, with RDFLib's results and at about its speed. Pass the query as text to run it natively. A prepared query with `SERVICE` now raises `RuntimeError`, also from RDFLib's own graph classes on our store, which opened the address before. Prepared updates still raise `TypeError`.

## Corrections for threads

**Threads can read the prefixes of a graph while others read or bind them.** `RuntimeError: Namespace bindings are busy during mutation or publication` came when several threads were the first to query, serialize or read the prefixes of a new graph, or bound prefixes at the same time. `dictionary changed size during iteration` came when one thread read the prefixes while another bound one. Now they wait for each other for a moment. `bind` during the commit of a transaction still raises the first error.

**Prefixes that another thread binds no longer stop a `parse`, inference, a transaction or a validation.** These raised `Namespace bindings changed during transaction preparation` or `Graph namespaces changed while processing validation output`, even if the other thread only read the prefixes of a new graph for the first time, or committed a transaction. One thread was enough: the first query of a new graph outside its open transaction made the commit fail. Now all prefixes stay. If both bind the same prefix to different namespaces, the result is that of RDFLib for the same calls after each other, with those of the transaction last: normally its prefix gets a number. A validation report uses the prefixes of its start.

**A prefix of a document could be lost while another thread wrote the graph.** `serialize` and `qname` make up a prefix such as `ns1` for a namespace without one. If a parse ended at that moment, `ns1` took the place of the prefix in the document. A made-up prefix now never replaces one that a document or your program gave. At the end of a parse or transaction in another thread, `serialize` could also write full IRIs, and RDF/XML output and `qname` could raise `Namespace bindings are busy during mutation or publication`. They now wait for that short moment. A process that was forked at that moment gets this error; its first read of the prefixes waited forever before. The statements were always right. A store of your own with its own `bind`, `prefix` or `namespace` still works as in RDFLib, also in this respect.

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

## The text of XML literals

**RDF/XML with `rdf:parseType="Literal"` now gives the text that RDFLib gives, with a few exceptions.** Until now each literal declared all namespaces of the document, also those it did not use. It now is exclusive canonical XML, and declares only those that its elements and attributes use. If you compare new graphs with files written by earlier versions, such literals differ. The README lists where RDFLib's text is still different. All W3C tests for RDF/XML now pass, 1.1 and 1.2.

## More formats to read

**`Graph().parse("https://…")` now reads what a web server sends as `text/turtle`, `application/n-triples`, `application/n-quads`, `application/trig` or `text/n3`.** Every earlier version raised `NotImplementedError` for these, and also for `format="text/turtle"` and the other media types, although RDFLib reads them all. If the server sends another type, such as `text/plain`, the extension of the address decides, as in RDFLib.

**On a `Dataset(default_union=True)`, the `WHERE` of an update now searches all graphs, as in RDFLib and as queries already did.** Until now it searched only the default graph, so that an update could change nothing without an error. What it inserts or deletes without `GRAPH` is still only in the default graph. Without `default_union` nothing changes.

RDF in TriX, HexTuples and RDF Patch can now be read too, with RDFLib's own parsers, and so can formats for which you register a parser yourself. An unknown format raises RDFLib's `PluginException` instead of `NotImplementedError`, and `publicID` no longer decides the format.

## SHACL rules that added wrong facts

**A misspelled name in `sh:condition` or `sh:filterShape` made a rule add facts about every node, without an error.** If you use one of them, run your rules again. The same happened with an empty node `[]`, an empty list, or a name about which the shapes graph gives only a label.

| In the shapes graph | Before | Now |
| --- | --- | --- |
| `sh:condition :Adlut`, with no shape of that name | the rule applied to all its target nodes | an error, as in pySHACL: "A SHACL Rule Condition must be an existing well-formed SHACL Shape." |
| `sh:filterShape :Adlut`, in a rule or in `sh:expression` | the filter kept every node | an error with the name of the missing shape; pySHACL stops with a `KeyError` |

A shape without a type that has a constraint or only a parameter, such as `[ sh:nodeKind sh:IRI ]` or `[ sh:closed false ]`, still works as a condition. pySHACL 0.40.2 refuses it, although it is a shape by section 2.1 of SHACL.

Two differences are on purpose:

- What makes a node a shape in the draft of SHACL 1.2 also counts, such as only `a sh:ShapeClass` or only `sh:targetWhere`. pySHACL 0.40.2 refuses these as a condition.
- That draft also takes every name after `sh:condition` for a shape, so a misspelled name would be an empty shape that every node meets. Here it stays an error, as in pySHACL. The case `rule-condition-only-named` of shacl-conformance expects the draft's result.

## Errors about a wrong shapes graph

**An error from SHACL validation in a worker process now reaches its caller.** With `ProcessPoolExecutor` it became a `PicklingError`, and with `multiprocessing.Pool` a `MaybeEncodingError`, so `except ValueError` did not catch it.

An error also tells which kind of declaration is wrong: a shape, a constraint, a rule or something else. The next version of pyshacl-turbo uses that to raise the classes of pySHACL, such as `ShapeLoadError`. The new classes are subclasses of the ones from before, so your `except ValueError` keeps working.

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

A graph can therefore get an error that it did not have, or lose a wrong one. `inf`, `-inf` and `nan` stay valid as `xsd:double` and `xsd:float`, because RDFLib writes `INF` and `NaN` that way. In a graph that RDFLib has read, some invalid literals are not reported, because RDFLib has already replaced their text by a valid one: `"!"^^xsd:base64Binary` by an empty text, `"junk"^^xsd:boolean` by `false` and `"1_0"^^xsd:integer` by `10`. When a graph uses a container number above 100,000, the container axioms describe only the numbers that it uses. `docs/owlrl-bugs.md` has all differences.

**An incomplete list in an OWL axiom gave wrong conclusions.** This happens when only a part of an ontology is loaded: an import is missing, or a file was cut off. The conclusions of `infer`, owlrl-turbo and pyshacl-turbo with `inference="owlrl"` or `"both"` can now be fewer than those of owlrl and pySHACL:

```turtle
ex:Parent owl:intersectionOf ex:list .
ex:list rdf:first ex:Person .       # the rest of the list, with ex:HasChild, isn't loaded
ex:ann a ex:Person .
```

| List | Before | owlrl | Now |
| --- | --- | --- | --- |
| cut off, as above | `ex:ann a ex:Parent` | the same | nothing |
| missing or empty (`rdf:nil`) | everything with a type is an `ex:Parent` | nothing | nothing |
| a loop in `owl:intersectionOf`, `owl:unionOf` or `owl:oneOf` | the closure finishes | `ValueError` | `ValueError` with the name of the list |

The wrong types also made `sh:class` accept things, so violations were missed. In the same way a cut-off list of `owl:hasKey` made different things the same, and a cut-off `owl:propertyChainAxiom` gave the conclusions of a shorter chain. A list is complete when every cell has `rdf:first` and `rdf:rest`, with `rdf:nil` after the last one. pySHACL still gives `ex:ann a ex:Parent` here, because owlrl uses the members that it finds, although OWL 2 RL needs the whole list.

Every earlier release of rdflib-turbo has these mistakes with lists, and a graph that was saved with wrong conclusions keeps them.

What to do: load the whole list, usually by loading the missing import, and infer again from the original data. The conclusions that hold for each member by itself stay, such as the superclasses of `ex:Parent`. If a closure now stops with `List contains a recursive rdf:rest reference: <...>`, repair the list with that name; a loop in a list that no OWL axiom uses stops nothing.

**With two values in one list cell, the conclusions depended on the order of the statements.** A cell gets a second value when a member has another name by `owl:sameAs`, or when two files describe the same list differently:

```turtle
ex:Parent owl:intersectionOf ex:list .
ex:list rdf:first ex:Person ; rdf:rest ex:cell .
ex:cell rdf:first ex:Employee, ex:HasChild ; rdf:rest rdf:nil .
ex:ann a ex:Person, ex:HasChild .
```

By OWL 2 RL, one value per cell is enough, so `ex:ann` is an `ex:Parent`. Every earlier release of rdflib-turbo could miss that:

| Rule | Before | owlrl | Now |
| --- | --- | --- | --- |
| `owl:intersectionOf` | needed the types of all values | uses only the first value in the graph | each value counts |
| `owl:hasKey`, `owl:propertyChainAxiom` | used only the first value that it found | the same | each value counts |
| `owl:AllDifferent`, `owl:AllDisjointClasses`, `owl:AllDisjointProperties` | compared only the first value that it found, so contradictions were missed | the same | each value counts |

The result could also change when the same statements arrived in two steps instead of one. The same holds for a cell with several `rdf:rest` values. The values of one cell are alternatives: they are never two members of the list.

Who must infer again: everybody whose OWL lists can have such a cell, so mostly those who use `owl:sameAs` for classes, properties or members of `owl:AllDifferent`, or who load several versions of an ontology together. Such a closure can now have more conclusions and more error messages. Nothing that was right goes away, and graphs without such cells give the same facts as before. This query finds the cells after inference:

```sparql
SELECT DISTINCT ?cell WHERE {
  { ?cell rdf:first ?a, ?b } UNION { ?cell rdf:rest ?a, ?b } FILTER(!sameTerm(?a, ?b))
}
```

**A very long `owl:propertyChainAxiom` could end the program.** Such chains now work.

**Some `xsd:anyURI` texts are reported as in owlrl again.** Since 0.2.68 every text was accepted. Closures with `owlrl` or `both` again report one that starts with `:` or with a `%` without two hexadecimal digits, and one with a host in broken square brackets, such as `:a`, `%zz` and `http://[`. `?x` stays valid. SHACL and the rest of rdflib-turbo don't change.

## Language tags keep their case

`"colour"@en-GB` stays `"colour"@en-GB`, in memory, on disk and in every format, as in RDFLib. Until now it came back as `"colour"@en-gb`. Tags are still compared without regard to case: a search for `"colour"@en-gb` finds it, and adding that adds nothing.

A program that compares `literal.language` with a text in lower case may have to change: use `literal.language.lower()`, as with RDFLib.

`rdflib_turbo.compare` and `Graph.isomorphic` ignore the case too. With the alias on, `rdflib.compare` does the same if at least one of the graphs is native, and the graphs that it returns keep the tags as written. For graphs of RDFLib alone it answers as before. With the alias off it is RDFLib's own module and compares the text of tags: it can then call graphs different that differ only in case, and even an exact copy of a graph that has one tag in two spellings. Use `rdflib_turbo.compare.isomorphic` there.

Two triple terms that differ only in the case of a language tag are now equal in Python, as they already were in a graph.

Databases on disk need no conversion. What an older version wrote stays in lower case until the statement is removed and added again. An older version can still open a database that this one wrote, and shows lower case.

## Relative names in documents without a base

**JSON-LD lost statements without a message.** `{"@id": "#a", "http://e.org/p": "x"}`, given as text, bytes or a stream without `publicID`, gave an empty graph. RDFLib resolves such names against the current folder, and now rdflib-turbo does too. Read your JSON-LD again if it has names without a base.

Turtle, TriG and N3 with such names raised "relative IRI <#a> without a base". They now give what RDFLib gives. A `publicID` that is relative itself works too.

**Names can change without an error: the `base` of a graph no longer counts when you read.** `Graph(base="http://e.org/").parse(data="<a> <b> <c> .")` gave `http://e.org/a`. RDFLib uses that base only for writing, and gives a name in the current folder. If you relied on it, give the base when you read: `parse(..., publicID="http://e.org/")`.

**RDF/XML as text still uses the `base` of the graph** if nothing else gives a base. Without one it is still an error: RDFLib keeps `#a` as it is, which means nothing outside the document. An RDF/XML file opened with `parse(file=...)` now has its path as base. `Store` has not changed.

**SPARQL without `BASE` accepts relative names**, as in RDFLib: `INSERT DATA { <a> <b> <c> }` adds exactly these names. It raised an error such as "expected GRAPH". Queries of RDFLib's `prepareQuery` accept them too, also in `BASE` and `FROM`: those raised "No scheme found in an absolute IRI".

## Reading with more options

RDF/XML bytes that call UTF-8 `utf_8`, `U8` or another name that Python has are read. Only `utf8` and `UTF-8` worked. `bnode_context` and `skolemize` work for N-Triples and N-Quads, so several documents can share their blank nodes.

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

**An error in a shapes graph says which kind of declaration is wrong.** The next version of pyshacl-turbo uses this to raise the classes that pySHACL raises: `ShapeLoadError`, `ConstraintLoadError` or `RuleLoadError`. They are also a `ValueError`, or a `NotImplementedError` for an unknown type of rule, so an `except` that works now keeps working.

Native exact-term RDF Dataset with parsing, serialization, SELECT/ASK/CONSTRUCT/DESCRIBE, atomic inference and explicit RDFLib conversion. Twenty-five platform wheels cover CPython 3.11 through 3.15, with a separate native wheel for each interpreter and platform.

The dataset runtime is shared with [owlrl-turbo](https://github.com/legra-ai/owlrl-turbo) and supports borrowed native SHACL validation through [pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo). Default-graph inference journals additions instead of cloning all six indexes, and retains only distinct new statements per round. Failure atomicity, graph destinations and exact term identity are preserved. An opt-in phase heap profiler and a required native allocation budget accompany the installed-wheel pipeline benchmarks.

This is a limited alpha API, not a complete drop-in replacement. See the README and ADRs for scope, intentional reference differences and remaining work. No performance claim is made.

Describes pyshacl-turbo, rdflib-turbo and owlrl-turbo only as companion turbo
projects. They are independent of the Legra platform. Reuse of public legra-ai
repositories does not imply platform membership.
