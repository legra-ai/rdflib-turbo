# ADR 0045: Evaluate RDFLib initial query bindings in native algebra

Status: Implemented; installed-wheel query and coverage verification passed

RDFLib initial bindings are an initial query context, rather than textual
substitutions or a VALUES clause. They can bind variables hidden by a nested
projection; an unused binding does not extend SELECT output; BIND can replace
a context binding. Strict SEP-0007 substitutions have different scope and
conflict rules and keep their existing API.

Queries and updates select this context mode only when at least one value is
given or their text has EXISTS (see below). An empty mapping gets ordinary SPARQL evaluation and its optimizer. An
earlier version of this decision used the mode for an empty mapping too, which
copied errors of RDFLib into every query. Prepared RDFLib query objects always
use the mode, because they carry RDFLib's algebra.

In the mode a group sees its own variables and the given values, and nothing else
of the outer group (SPARQL 1.1, 18.2.1). This holds for BIND, for FILTER, for the
condition of OPTIONAL and for a subquery, which hides what it does not return.
RDFLib lets the outer variables through in several of these places; its own
`forget` shows that this is not meant, and the W3C tests filter-scope-1, bind07 and
subquery13 fail. EXISTS is the exception: its groups see the outer row. An unused
given value must therefore not change an answer, except in the domain of MINUS and
for a BIND in a nested group of EXISTS, where RDFLib's behavior stays.

A variable that a group mentions without always giving it a value (UNDEF, OPTIONAL,
one side of UNION) does not get the outer value beforehand. It is compared afterwards,
so COUNT, GROUP BY, BOUND and BIND in the group find it without a value. Checked with
60,000 random queries against a literal evaluator of section 18: without given values
both modes agree with it. SPARQL does not define given values, so there RDFLib decides:
expressions and aggregates always see them, and MINUS only where the group has them.
With a given value RDFLib differs in 7 of the 60,000 answers because of two errors of its
own, which need no given value: it binds a missing GROUP BY value to None, and it can lose
a row of VALUES before an OPTIONAL without a match.

Transport parameter terms through the existing typed exact-term boundary.
Never interpolate values into query text or invoke RDFLib's Python evaluator.
Execute against the caller's selected graph, union dataset or pending native
transaction. Invalid parameters abort an explicit transaction even when the
caller catches the error.

The explicit evaluator initial-context mode lowers original parsed algebra
with RDFLib's lazy-join eligibility and OPTIONAL retry variable scope. Preserve
that metadata before lowering basic graph patterns: a basic graph pattern's
internal joins differ from original nested Join, DISTINCT and Slice barriers.
EXISTS retains its original unsimplified group wrappers through an explicit
parser mode. Its joins evaluate independently, matching RDFLib's separate
translation path; its OPTIONAL expressions retain original source scope.
A prepared query gives the same rows whatever its private `lazy` and `_vars`
attributes hold: in RDFLib they decide where values leak and which rows OPTIONAL
loses.

RDFLib's order applies to a query with a given value, to a prepared query, and to
every query or update whose text has the word EXISTS. The other ones use SPARQL's
own order and the optimizer. EXISTS is included because section 18.6 leaves open
what a subquery, BIND, VALUES or MINUS in it sees of the outer row, so there the
answers are RDFLib's. In a subquery inside EXISTS, triple patterns and paths see the
whole outer row. Conditions and BIND see only the variables that the subquery returns
and the given ones. On the right side of MINUS in EXISTS they see only the given ones. Two answers differ from RDFLib, which finds nothing: a filter in
a plain nested group, and a filter on a variable that the subquery returns.
Ordinary SPARQL parsing and preparation remain unchanged.

RDFLib-mode lazy joins stream the correlated right side, restore global initial
bindings when creating its context, and merge the left row with RDFLib's
precedence. A BIND whose value differs from that of the outer group drops the
row, as a join does; it may still replace a given value. OPTIONAL streams matches and retries with the original source
variable scope. MINUS keeps its independently evaluated sides and retains
global binding domains. Each projection restricts its explicit output domain,
including DESCRIBE's selected resources. Independent joins check compatibility
directionally: iterate the left explicit domain and look up each value in the
right row, consulting initial bindings for absent keys. That lookup must not
insert keys into the right row, because MINUS observes the explicit domain.
Independent joins materialize the right-hand solutions and stream left-hand
rows. They keep duplicates, which RDFLib loses in a Python set (18.5, Join).

Do not apply the ordinary SPARQL optimizer to this order-sensitive algebra.
Its join reordering and projection assumptions are invalid for these context
semantics. Optimize only individual BGP leaves to select indexed hash-join
keys without reordering their enclosing groups. Explicitly disabling
optimizations suppresses this leaf optimization too.
The native indexed dataset adapter remains the execution backend;
this does not copy the input relation. Query-plan caching for ordinary SPARQL
continues to use the existing bounded cache. Parameter values are never cached.

Verify native algebra regressions, paired original-RDFLib query results,
projection and barrier behavior, exact terms, selected contexts, transaction
read-your-writes and rollback, and the installed wheel's Python coverage.
Prepared Python query/update objects remain a separate unsupported contract.

SPARQL UPDATE uses the same explicit typed initial context and ordered algebra
lowering for each DELETE/INSERT WHERE operation. Its template result projection
also includes supplied globals absent from WHERE; ordinary SELECT projections
remain restricted. Template lookup reads the explicit row first, then its
immutable initial context for variables hidden by nested projections. This does
not restore hidden variables to SELECT row domains. BIND overrides are local to one semicolon-separated operation,
and every operation starts with the original globals. INSERT DATA ignores them.
Python validation errors (including processor/options, source and parameter
encoding) abort an explicit transaction even when caught, before native dispatch.
Named Graph UPDATE remains explicitly unsupported; it is never redirected to the
default graph.
