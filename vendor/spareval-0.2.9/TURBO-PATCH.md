# Local patches to spareval 0.2.7

Small identity-prefix projections reuse their owned child tuple when there are
no outer bindings and the RDFLib initial-binding policy is inactive. Truncation
drops private body variables without copying the retained terms into a second
heap allocation per row. Reuse is limited to buffers of at most four slots so
narrow projections cannot retain wide child buffers. Trailing unbound slots are
trimmed to match the copied projection's canonical row domain, preserving
equality and hashing for DISTINCT. Other variable mappings and binding policies
retain their existing projection semantics. The native
RDF1 allocation regression runs in the isolated allocation-budget inventory;
SELECT bag, variable-order and correlated-binding controls cover the same path.

Upstream Oxigraph revision: `0e81a29d27575ab69e7f85ea9c7f1058b277fcd0`.
MIT and Apache-2.0 license texts and original archive provenance are retained.

The prebinding patch supplies initially bound variables to the optimizer;
see `../sparql-prebinding.patch` and ADR 0004.

The explicit `with_initial_bindings` API evaluates RDFLib query contexts, separate
from strict SEP-0007 substitutions. It retains hidden initial variables while
projecting only declared SELECT/DESCRIBE outputs. Its ordered sparopt lowering
preserves lazy-join and OPTIONAL scope metadata; native streaming evaluation
matches correlated-context merge precedence and global-binding reinstatement.
Ordinary SPARQL preparation and strict substitution scope remain unchanged.
See rdflib-turbo ADR 0042 and native/public initial-binding regressions.

Unless initial bindings are set, a group starts from its input row. Upstream started
from an empty row, so a substituted variable had no value in HAVING, in expressions of
the SELECT, in ORDER BY and outside an aggregating subquery. See
`tests/test_shacl_aggregate_queries.py`.

MINUS does not count the variables in spargebra's list `unshared` when it looks for a
shared one. The list is empty for ordinary queries, so they do not change. See
`tests/test_shacl_given_variables_in_subqueries.py`.

The opt-in `cached-query-plans` feature reuses immutable optimized graph patterns
in a process-local 128-entry LRU. Exact parsed patterns and sorted initial bound
variable names form the key; execution values, current data and registered
callbacks are never cached. SELECT, ASK, CONSTRUCT and DESCRIBE share this path.
Explicit `without_optimizations()` bypasses the cache. Without the feature, each
execution still performs its own optimization. See ADR 0025 and `src/plan_cache.rs`.

The opt-in `undefined-functions-as-expression-errors` feature changes only the
unregistered scalar-function arm in expression evaluator construction. An
unknown function returns an expression error (`None`) at evaluation time, so
FILTER, BIND, COALESCE and logical operators can handle it. Without this feature,
upstream's UnsupportedCustomFunction construction error remains unchanged.
Registered callbacks and unsupported aggregates are not changed by this patch.

The engine enables this feature for pySHACL compatibility under ADR 0012.
`tests/test_undefined_functions.py` checks the expression contexts, and
`test_sparql_function_error_cannot_become_a_conforming_report` keeps registered
callback failures visible.

The separate opt-in `exact-custom-function-terms` feature retains RDF terms
across registered custom-function calls. Arguments and returned terms bypass
`ExpressionTerm` canonicalization, preserving noncanonical numeric lexical
forms and plain versus explicitly typed strings. Enclosing value expressions
continue to request value semantics. The feature enables oxrdf's local
`rdf-10-string-identity` feature and is used under ADR 0015.

This feature also preserves terms produced by `xsd:string(...)` and `STRDT`,
including `IF` and `COALESCE` branches containing ordinary value expressions.
Explicit string constructors must not pass through `ExpressionTerm::StringLiteral`,
which loses their datatype spelling. `STR` and `CONCAT` continue to produce plain
strings. See ADR 0022 and `tests/test_literal_identity.py`.

`make test-sparql-evaluator` tests upstream callback behavior with the feature
disabled and exact terms with Turbo's features enabled. The standalone manifest
uses the same local oxrdf/spargebra/sparopt patches, with its own pinned lockfile.
It is excluded from the main workspace to prevent feature unification from
silently enabling the compatibility features during the default-mode test.
# Borrowed scoped custom functions

`QueryableDataset::scoped_custom_function` supplies a lifetime-bound Rc callback
for functions that query the same borrowed source. Explicit evaluator-registered
functions take precedence. The expression evaluator resolves both ordinary and
exact-term calls through this capability. No callback or source is retained
beyond the query lifetime, and the source need not be cloned into an Arc Dataset.


The opt-in `exact-term-builtins` feature enables `exact-custom-function-terms`
and evaluates STR and DATATYPE against original RDF terms when available. Numeric
value expressions retain normal value semantics. Without the feature, the upstream
builtin paths remain unchanged. The transactional Store enables this feature;
see rdflib-turbo ADR 0006 and `src/store_tests.rs`.

The opt-in `rdf-set-union` feature deduplicates exact subject/predicate/object
tuples when multiple source graphs form the query's default graph. Deduplication
happens before graph-pattern evaluation, preserving SPARQL solution bags; it is
not SELECT DISTINCT or output filtering. Both union-of-all-graphs and explicit
multi-FROM datasets use this path. Feature-off upstream behavior is unchanged.
Native Graph/StoreDataset regressions retain two identical projected bindings
from two distinct triples while collapsing copies of the same triple across
contexts. See rdflib-turbo ADR 0008.

CONSTRUCT result deduplication now stores query-local exact term identities and
compact three-integer keys instead of retaining an owned copy of every triple.
Variable terms use the QueryableDataset sameTerm equality contract; template
constants keep bounded external identities, including variable/constant equality.
Constants and generated blanks do not require dataset internalization. Existing
validation, blank/quoted bypass and cache clearing remain intact. See rdflib-turbo
ADR 0028, persistent construct regressions and the unchanged inference heap budget.

On 64-bit targets the result cache stores three checked u32 identities whenever
all three fit, and keeps larger triples in a separate exact usize-key set. The
sets are disjoint by key range; no ID is truncated or compared as a fingerprint.
Both sets share the existing total result-count limit and clear together with
variable identities. An empty large-ID set allocates no table. 32-bit targets
retain the original usize keys. Allocation regressions compare actual requested
cache bytes with the former full-width set, separately from pipeline RSS.

The Dataset adapter delegates validated statement filters to the lifetime-safe
Dataset pattern iterator, eliminating copied graph bindings and unrelated graph
decoding. Preserve the SPARQL named-only wildcard graph rule separately. Exact
scope/kind/lifetime tests and the large-binding allocation budget cover ADR 0029.

# Independent RDFLib join lookup

Original independent joins distinguish the explicit solution domain from
initial-binding lookup. Directional compatibility consults initial values for
missing right-side keys without restoring hidden projected keys to the domain.
These joins stream left rows against a distinct right-hand solution set.
Ordinary SPARQL joins retain their existing compatibility rule.

# RDFLib update context

DELETE/INSERT preparation uses the same explicit RDFLib algebra lowering as
queries. Its private output projection retains initial globals absent from WHERE
so mutation templates can read them, while BIND can replace their local values.
Each prepared operation starts from the immutable original initial context.
Template variable lookup consults that context for keys absent from a projected
solution, without changing the projection's explicit row domain.
Ordinary SPARQL update evaluation retains its original output domain.


Prepared RDFLib query objects can supply an owned native plan whose exact source
algebra is checked before execution. Explicit join/OPTIONAL metadata remains in
that immutable plan; the evaluator neither reanalyses it nor shares it through
an object-identity cache. Source-query parsing and ordinary optimizer paths are
unchanged. Native prepared-query regressions cover the four forms and metadata.

`PreparedQuery::execute_inference_construct` is a separate backend-only head
capability. It accepts CONSTRUCT only and returns full-Term generalized triples
through the same template evaluator, constant identities and compact duplicate
cache. Typed strict/generalized projections keep ordinary execute and
QueryResults::Graph unchanged. Inference propagates source and externalization
errors, including nested RDF12 templates; the ordinary projection preserves its
existing behavior. Missing bindings do not create a term; bound invalid nested RDF
triple positions fail explicitly for inference, while ordinary CONSTRUCT keeps
its existing invalid-head omission. Blank labels remain scoped to each solution. Publication
policy, including new literal-predicate refusal, belongs to inference Pending.
This capability does not loosen parsers or expose generalized public CONSTRUCT.
The parallel `explain_inference_construct` path preserves actual body statistics;
execute delegates to that same evaluation. Measured positive body work and the
ordinary strict execution remain equal on valid RDF fixtures. Wrong query forms
remain errors and empty valid CONSTRUCT graphs remain successful empty results.

Plain execution does not read the planning clock. `QueryExplanation` reports a
planning duration only for an explained query; execute, which discards the
explanation, skips the two wall-clock reads per prepared query. The evaluator
reads the clock for `NOW()` on its first use and shares that one instant with
every clone in the evaluation, so a query without `NOW()` reads no clock.

# Comparison and sort order

Two parts are taken from spareval 0.2.10 (Oxigraph 0.5.14) ahead of the upgrade:
`<`, `<=`, `>` and `>=` for two booleans, and `LiteralSortKey`, the order of ORDER BY,
MIN and MAX. The former order compared some pairs by value and others by text. That
is not an order, so the sort panicked on a mix of numbers and numeric strings.

Two differences from 0.2.10 remain local. `sort_group` puts literals of different types
in RDFLib's order, by datatype IRI, with all numbers in the place of xsd:integer. In 0.2.10
the groups have another order, and `false` and `true` sort among the numbers as 0 and 1.
A comparison of two numbers of which one is NaN is false, where 0.2.10 gives an
expression error, or true for `NaN <= NaN`. Keep both, and `src/order_tests.rs`, when
upgrading.

`cmp_literals` compares two values of one common type directly, because sorting does that
for every pair of rows. All other pairs go through the sort key. A test compares both ways
for all pairs of a list with every type. MIN, MAX and the DISTINCT aggregates read the term
or the value of a variable only for the rows that need it.

The casts from xsd:string that ignore surrounding whitespace are also from
0.2.10. The other changes of 0.2.10 are not included.

# Numbers beyond the fixed-size types

An integer beyond 64 bits, or a decimal beyond `Decimal`, stays an `OtherTypedLiteral`.
`src/big_number.rs` gives it a value for comparison, sorting, arithmetic, SUM, AVG, ABS,
CEIL, FLOOR, ROUND, isNumeric, casts and the effective boolean value. The operators go there only when an
operand is an `OtherTypedLiteral` or when the fixed-size result overflows, so ordinary
numbers keep their path. It adds the dependency bigdecimal, which the engine has already.

# Exact results of MIN, MAX and SAMPLE

These return the very term of the input, not its canonical value: `"1"^^xsd:long` stays
`xsd:long`. DISTINCT in an aggregate compares terms too.

Making a term costs more than the value, so an aggregate only does it for an expression that
can return a term which its value doesn't keep. `can_return_exact_term` in `expression.rs`
decides that for each kind of expression and function, without a wildcard. Every other
expression uses its value, also as the key for DISTINCT, where one moment in two time zones
counts as two terms. `xsd:string(...)` is a text with a fixed datatype, so it needs no term
either. The arguments of IRI, BNODE, STRDT, STRLANG and the hash functions follow the same
decision, and a fixed language in STRLANG is checked once.
`aggregate_term_tests.rs` checks that an aggregate gives the term of BIND.

# Texts

ORDER BY sorts texts without a language first, then by language tag and by text, as
RDFLib does. `=` and `!=` compare two values of the same type xsd:normalizedString,
xsd:token or xsd:language.

# GROUP_CONCAT

It joins the text of every value: of literals of any type as written, of IRIs, and the
label of blank nodes. The result has no language, which the W3C tests agg-groupconcat-04
and -06 want too. A solution in which a variable of the expression has no value is left
out, as in RDFLib. SPARQL calls that an error, and section 17.6 allows a value instead of
an error. Other expression errors still make the result an error. In 0.2.10 one value
that is not a string does that.

# Missing values, conditions and comparisons

SUM and AVG leave out a solution in which a variable of the expression has no value, and
MIN and MAX one in which their variable has none, as RDFLib does. SPARQL 1.1 calls an
unbound value an error; only COUNT drops errors by its definition, but section 17.6 allows
an implementation to return a value instead of an error. All other errors stay errors, so
the W3C test agg-err-01 passes.

A text with a language is a condition: true unless it is empty (SPARQL 1.1, 17.2.2, and
RDFLib). The draft of SPARQL 1.2 makes it an error (17.2.3). So the W3C
test expression/not-not of SPARQL 1.2 fails for a text with a language, on purpose. `<`, `<=`, `>` and
`>=` of an IRI, a blank node or a literal of an unknown datatype are errors, also for a term
and itself. SUBSTR accepts integers of any size.

# IRI, BNODE, STRDT, STRLANG, hashes and LANGMATCHES

They accept the arguments that RDFLib accepts, also where SPARQL has an error; section
17.6 allows that. IRI uses the text of any literal, and gives a relative IRI if the query
has no base. BNODE accepts any literal as label. STRDT takes a text as datatype, and STRLANG the text of any literal as language.
MD5, the SHA functions and LANGMATCHES accept a text with a language. The value of STRDT
must be a text without a language, and an empty language in STRLANG is an error: the W3C
tests strdt01, strdt03-rdf11 and lang-basedir/strlang want that, and RDFLib fails them. A text with a space or another character that no IRI has is still an
error, where RDFLib returns an IRI that cannot be written. See `src/term_constructors.rs`.

# Scope of variables with initial bindings

With `with_initial_bindings` a join hands the rows of its left side to its right side.
`src/variable_scope.rs` limits what the expressions of the right side see to the variables
of their own group and the given ones, so the answers are those of the ordinary mode.
BIND drops a row when the outer group has another value for its variable. A subquery hides
the variables that it does not return. The right side of a join does not get the values of
variables that it mentions but may leave without a value; they are compared afterwards.
MINUS compares the variables of its own group. Nothing of this applies inside EXISTS, where
every group sees the outer row, filters too. Only a subquery in EXISTS hides the outer
row from its conditions and from BIND, but for the variables that it returns. In the initial-context mode the conditions on
the right side of MINUS in EXISTS don't see the outer row either, as in RDFLib.

A key of a group in such a subquery can have its value from the outer row, and so can the
aggregates. HAVING gets the outer value through SAMPLE, as in RDFLib.

In the ordinary mode a subquery in EXISTS hides those variables too, but its triple patterns
and paths see the whole outer row (`seeing_outer_row`), as in RDFLib and pySHACL: upstream
gives `FILTER EXISTS { { SELECT ?v { ?s :q ?v } } }` the same answer for every `?s`.
Conditions, BIND and nested EXISTS there don't see a value that the outer row has
(`hidden_outer_value`, used by the lookup of every variable), while aggregates and group keys
do. An open difference: the optimizer replaces `BOUND(?s)` by true before that.
RdfLibIndependent joins keep duplicates. The keys and aggregates of a group see a given value,
also after a subquery that does not return it, as in RDFLib.

# Paths of length zero

A fixed or given end of `p*` or `p?` reaches itself, also when it is not in the graph
(SPARQL 1.1, 18.4), and in every named graph for `GRAPH ?g`. The end of a path that gets
its value from a join must be in the graph. In EXISTS the values of the outer row are fixed
ends too (18.6): `src/outer_row.rs` hands them to the paths. So is the value of a
substituted variable, such as `$this` in SHACL.

# Blank node labels and the cast to xsd:string

BNODE("label") gives a new node in each row, and the same one for a label within a row
(17.4.2.9): `src/row_labels.rs` shares the labels in a chain of BIND, which is also how the
expressions of a SELECT are evaluated. xsd:string writes the value as XPath does, so `1E0`
becomes `1` and `1e7` becomes `1.0E7`; STR keeps the text. Oxigraph 0.5.14 has none of the
changes to paths and labels. Keep `src/path_tests.rs` and `src/variable_scope_tests.rs`.

A subquery in a loop join remembers its rows for each key (`remembered_rows.rs`). The key is all
that it gets from the row outside: the terms, or no value, of the variables that it returns, except
those that it calculates. The rows are kept once the subquery has given its last row without an
error, so `ASK` and `LIMIT` can still stop early. All subqueries of one evaluation together keep at
most 100,000 rows, a key counting as one row more, and 32 MiB; beyond that they are evaluated as
before. After 4,096 different keys without one that came again, nothing more is kept for that
subquery. A subquery with `RAND()`, `UUID()`, `STRUUID()`, `BNODE()`, `SERVICE` or a function of the
user is not evaluated in a loop at all. See `subquery_join_tests.rs`.
