# Local ordered query lowering

The upstream crate is sparopt 0.3.7 from the Oxigraph project (MIT OR Apache-2.0).

`GraphPattern::from_rdflib_algebra` retains original query evaluation boundaries.
Lazy-join eligibility is determined from source algebra before BGP lowering adds
internal joins. Original Join, DISTINCT, and SLICE nodes block parent lazy joins.
OPTIONAL carries the original left-variable scope used by RDFLib 7.6.0's retry,
including its VALUES-row, hidden-projection, and BIND-expression distinctions.
Translated EXISTS graphs retain context handling without query-level lazy analysis.
The enclosing query's lazy analysis sees raw EXISTS syntax, not the translated
expression graph; internal group/Distinct/Slice nodes therefore do not block an
outer lazy join. Tests retain both sides of this source/translation distinction.

Only individual BGP leaves use the existing optimizer, allowing indexed/shared-key
plans without moving BIND/projection/group boundaries. The explicit unoptimized
entry point disables even leaf optimization. Ordinary From conversion and the
standard optimizer entry points remain unchanged. Tests cover source-node identity,
EXISTS wrappers, OPTIONAL scope, and optimized/unoptimized leaf plans.


Raw EXISTS scope traversal differs from translated query scope: raw Bind includes
expression-only names, InlineData exposes its declared VALUES names, and a
SubSelect contributes its preserved source PV rather than hidden execution names.
The single scope walker carries an explicit raw-expression traversal mode.
OPTIONAL metadata is optional: None denotes a translated EXISTS graph that never
received RDFLib's `_addVars` pass and therefore skips the unmatched-row retry.
Pinned source-set and explicit-versus-wildcard result regressions protect these
observed distinctions; no alternate Python evaluator is used.

`x IN ()` is false for a value of every type. Upstream took the effective boolean value of
`x` first, so it was an error for an IRI or a date.

The operands of `+` keep their order, as in sparopt 0.3.10. Upstream sorted them by their
hash, which depends on the names of the variables. `?date + ?duration` could so become
`?duration + ?date`, which is an error. Sorting `*`, `=`, `sameTerm`, `&&` and `||` changes
neither the value nor the error, so those are still sorted.

`GraphPattern::Minus` carries spargebra's list `unshared` through all optimizer passes.

A loop join hands each row of its left side to its right side. That is wrong if an OPTIONAL
in the right side binds a variable of that row, and upstream checks it, but not for an
OPTIONAL inside the right side of another one. `?w :r ?y OPTIONAL { ?n :r :a OPTIONAL
{ ?z :q ?y } } VALUES ?y { :c }` so gave `?n` a value (18.5, LeftJoin). Now both sides are
checked. See `test_an_optional_in_an_optional_beside_another_join` in the Python tests.

A loop join also works for subqueries and for groups with OPTIONAL or MINUS (`subquery_join.rs`).
Upstream evaluates those completely, however few rows they are joined with. The loop gives the
outer value to the subquery, which must not change its rows:

- A subquery gets only the values of the variables that it returns; a hidden variable with the
  same name is another one. A variable that it calculates itself, with `AS` or an aggregate, is
  compared afterwards. Its rows may not depend on `RAND()`, `UUID()`, `BNODE()` or a function
  of the user, which would run once for each outer row.
- `DISTINCT` and `GROUP BY` need every outer variable that they use to have a value in all rows,
  and it has to be a key of the group. A row without the value would take the outer one and fall
  together with another row. A group without a key and a pattern with `LIMIT` or `OFFSET` are
  always evaluated completely.
- In a group with `MINUS`, an outer variable that the right side uses has to have a value in
  every row of the left side, and the two sides have to share an outer variable anyway.
- `Lateral` in such a group is checked with the types that its left side gives, and a join is fit
  if both sides start from the same outer variable.
- Outside a subquery too, a pattern that makes new values with `RAND()`, `UUID()`, `STRUUID()` or
  `BNODE()` is evaluated once.

The loop is chosen unless it looks 100 times worse than one complete evaluation: beside all
subjects it costs a few per cent more, and beside a few rows one complete evaluation costs as much
as the data is large. `spareval` remembers the rows of each key, so keys that repeat cost nothing.
Inside the loop the joins of the subquery are ordered again, with the key as known. A
variable that `BIND` calculates counts as shared too, although it has no value if `BIND` fails. A
`MINUS` counts for the rows of its left side only, where the number of rows matters. The size of `MINUS` now includes its right side.
`spareval`'s `subquery_join_tests.rs` compares random queries with the plan without optimizations.
