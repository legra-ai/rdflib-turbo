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

`JoinAlgorithm::RdfLibLazy` carries a `LazyJoin` with `unsafe_variables`. These are the variables that an
expression of the two sides uses although not every row of its input has a value for them, the
names on the right side of MINUS that not every row of the left side has a value for, and the
hidden names of a subquery or EXISTS. A name that occurs nowhere outside the subquery, EXISTS or
MINUS is safe. The list is `None`, so the join never compares, if the sides of a MINUS are not
certain to share a variable: both sides see the outer row, so MINUS would find one there. `rdflib_names.rs` finds them once,
on the algebra, where the braces of GRAPH are still known. In doubt a variable is unsafe, and then
the join works as before. A prepared plan has no braces and no view of the whole query, so there
more variables are unsafe. Its
`optional_variables` are the variables that the expressions of a join inside OPTIONAL use. `given_variables`
are the compared variables that the right side gives a value in every row and uses nowhere without
it. The list is `None` inside OPTIONAL, inside an aggregate if a MINUS of the
join sees the whole outer row, because a count that is too low can make an update change more, and if the right side can give
something else the next time, as with UUID or SERVICE.

A join can run its right side for every row of the left side, if that gives the same rows as the
right side on its own. An EXISTS there used to see the whole left row, because upstream only looks
at the pattern inside it. Now the right side only gets the values of its own variables if an
EXISTS in it uses another variable of the left side: a projection around it (`LoopFit`). The
join puts the left values back. If the right side may have that variable itself, there is no loop.
Evaluating such a group once instead would be right too, but a SHACL constraint runs its query for
every focus node, and took more than 60 times as long for 10,000. The tests are
`crates/engine/src/exists_in_group_tests.rs`, because that crate turns the loop on.

A loop join hands each row of its left side to its right side. That is wrong if an OPTIONAL
in the right side binds a variable of that row, and upstream checks it, but not for an
OPTIONAL inside the right side of another one. `?w :r ?y OPTIONAL { ?n :r :a OPTIONAL
{ ?z :q ?y } } VALUES ?y { :c }` so gave `?n` a value (18.5, LeftJoin). Now both sides are
checked. See `test_an_optional_in_an_optional_beside_another_join` in the Python tests.

# GRAPH groups

Upstream writes the graph name of `GRAPH ?g { ... }` into every pattern of the group.
`src/graph_scope.rs` decides for which groups this gives the rows of SPARQL 1.1; the
others become `GraphPattern::PerGraph`. It also adds the check that a graph exists
where no pattern makes it, and lets a filter `?g = <x>` outside the group select the
graph. A SERVICE pattern keeps its own `GRAPH ?g` groups as they are written, without
the graph in use. The estimates for a bound and an unbound graph check were swapped
upstream. A join no longer passes a value into the expressions of an OPTIONAL that must
not see it. `graph_scope.rs` ignores the list `unshared` of a MINUS when it looks for a
variable that both sides share. The feature `per-graph-only` is for tests. See rdflib-turbo ADR 0100.
