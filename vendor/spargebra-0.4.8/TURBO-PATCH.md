# Local patch: externally bound aggregate projection variables

Upstream: Oxigraph spargebra 0.4.7, Apache-2.0/MIT; original license files retained.

The unmodified parser rejects `SELECT $this ?p (COUNT(?v) AS ?n) ... GROUP BY ?p`
because `$this` is not a grouping variable. SHACL supplies `$this` externally as
a constant for that evaluation. The opt-in `with_external_variable` API makes
those bindings visible to projection validation, without relaxing ordinary
SPARQL queries. It does not rewrite aggregates, groups, or query text.

Regression: tests/test_sparql.py::test_external_focus_variable_is_legal_in_aggregate_subquery.

## Opt-in RDFLib EXISTS query contexts

`SparqlParser::with_rdflib_query_context` preserves group-wrapper joins inside
EXISTS and NOT EXISTS. RDFLib 7.6.0 translates these expression graphs without
the query-level simplify/analyse pass: direct BIND, grouped BIND, and subqueries
therefore have distinct context/compatibility behavior. Ordinary groups and
default parsing retain their prior behavior. Scope is per parse; opening-brace
lookahead prevents a prefixed function from changing parser scope when PEG
alternatives backtrack. The focused rdflib_context_tests retain the distinction.


SubSelects inside this context retain `ProjectWithSourceScope`: execution variables
remain separate from raw source projection names (empty for SELECT *). RDFLib's
raw EXISTS `_addVars` treats explicit and wildcard projection differently even
when the resulting execution projections are identical. The default parser
continues to emit ordinary Project. Scoped pretty-printing retains wildcard
syntax; lowering consumes the annotation into an ordinary execution projection.

## The copies of ADD, COPY and MOVE

The parser rewrites these three to a DELETE/INSERT whose pattern without GRAPH means the
default graph itself. `copies_graph` tells such a pattern from the WHERE of a user, which
may search all graphs (`with_default_graph_as_union` in oxigraph).

## Variables that MINUS does not count as shared

`GraphPattern::Minus` has a list `unshared`. The parser always leaves it empty. A caller that
substitutes variables fills it with those that a side does not return: the evaluator passes
them through on both sides, so MINUS would take them as shared. The SHACL engine does this for
`$this`, parameters and arguments. The list has no SPARQL syntax and is not printed.

## Valid queries that the parser refused

`TRUE` and `False` are booleans in any case, like every keyword. CONSTRUCT, ASK and
DESCRIBE can have GROUP BY, and aggregates in HAVING: the rule against `SELECT *` with
groups is only for a written SELECT. An expression in a SELECT with groups can use the
variables of the earlier ones (18.2.4.4). GROUP BY can rename a variable:
`(?x AS ?t)`. See `src/query_syntax_tests.rs`.

## Variables in HAVING that are no keys

`HAVING(?v > 1)` takes a sample of `?v` in each group (18.2.4.1), as RDFLib does. Upstream
looks for `?v` after grouping, where it has no value, and so drops every group.

## Given variables

`with_external_variable` works for updates too, and so does `with_rdflib_query_context`.
In that context a SELECT may give the name of a given variable a new value.

## Variables that a pattern uses

`GraphPattern::on_used_variable` also reports the variables that a pattern does not return.
The package needs them to warn of a subquery that hides a variable (`SubqueryScopeWarning`).
