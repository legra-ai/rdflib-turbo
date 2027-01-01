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

The same option keeps a relative IRI without a base as it is, as RDFLib does. The default parser
refuses it, as upstream. Only a relative IRI goes through `Iri::parse_unchecked`, because that
reads the text a second time. Regression: tests/test_relative_names.py of rdflib-turbo.

## The copies of ADD, COPY and MOVE

The parser rewrites these three to a DELETE/INSERT whose pattern without GRAPH means the
default graph itself. `copies_graph` tells such a pattern from the WHERE of a user, which
may search all graphs (`with_default_graph_as_union` in oxigraph).

## Variables that MINUS does not count as shared

`GraphPattern::Minus` has a list `unshared`. The parser always leaves it empty. A caller that
substitutes variables fills it with those that a side does not return: the evaluator passes
them through on both sides, so MINUS would take them as shared. The SHACL engine does this for
`$this`, parameters and arguments. The list has no SPARQL syntax and is not printed.

## Functions that a statement calls

`Query`, `Update`, `GraphPattern` and `Expression` have `visit_called_functions`, for each
call of a function by its IRI. Regression: the tests in src/called_functions.rs.

## The spelling of language tags (rdflib-turbo ADR 0097)

The parser keeps a language tag as written; upstream makes it lower case.

## Relative addresses of LOAD

`LOAD` accepts a relative address when the request has no base, and keeps it as it is.
rdflib-turbo then resolves it against the working directory, as RDFLib does.

`parse_query_with_services` and `parse_update_with_services` also return the text of
each `SERVICE` part with the prefixes it uses, and name the part in the algebra after
its place in the text. The printed algebra is no substitute for that text: joins of
filtered groups lose their braces. A `SERVICE` inside another one is only in the text of
the outer one. `Expression::walk` is public.
