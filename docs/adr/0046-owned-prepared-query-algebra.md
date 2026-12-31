# ADR 0046: Execute owned prepared RDFLib algebra

Status: Initial implementation; RDFLib evaluates queries with other operators

Prepared RDFLib Query objects carry resolved prologue/algebra and observable
execution metadata. Original text is neither authoritative nor always present.
RDFLib's translateAlgebra mutates EXISTS expressions, drops OPTIONAL guards and
cannot represent all query forms. So text reconstruction is not an acceptable
execution path.

Snapshot the caller's current Query object into a typed owned native plan. Reuse
the exact RDF term transport. Preserve supplied Join.lazy and OPTIONAL source
variables, including absent versus empty metadata. Read the actual attributes,
including explicit caller overrides, instead of assuming mapping entries remain
authoritative. Raw EXISTS syntax and already translated EXISTS algebra are
separate accepted input shapes; snapshotting never mutates the caller.

The native evaluator owns an immutable prepared plan and its structurally derived
source algebra. Query form, construction template, dataset clauses and base IRI
remain actual typed query fields. Execution rejects a source tree different from
the plan's source instead of recomputing metadata or selecting another plan.
Only basic graph pattern leaves receive index planning. Prepared plans are per
invocation and never enter an object-identity cache or copy input storage.

The initial slice handles SELECT, ASK, CONSTRUCT and DESCRIBE with basic graph
patterns, joins, OPTIONAL, projection, filters, EXISTS, inline values, ordering
and slicing. This is partial native coverage, not a claim of complete operator
parity.

## Queries without a native translation

Expressions, aggregates, property paths and other operators that the snapshot does
not know used to raise `NotImplementedError` or `TypeError`, while RDFLib and the same
query as text worked. Until their native translation exists, RDFLib's evaluator runs
such a query over our graph.

1. **The choice comes before any evaluation.** Making the snapshot only reads the
   algebra. It raises `UnsupportedPrepared` for a part without a translation, and
   nothing else raises that type. No registered function and no entry of
   `CUSTOM_EVALS` has been called by then. An error of the native engine, a wrong
   initial binding or an interruption never starts a second evaluation. While
   `CUSTOM_EVALS` has an entry, RDFLib evaluates every query (ADR 0098).
2. **RDFLib gets the prepared algebra**, with the changes that a caller made to it, and
   never the text, except for `SERVICE` (point 4). Each evaluation has its own copy. RDFLib keeps the current row in an
   expression while it evaluates it, so threads that share a prepared query would lose
   rows or get values of other rows.
3. **The results are RDFLib's**, also where the native engine differs from it; the README
   lists the main cases. Without `ORDER BY`, the rows of a `SELECT` are found while the
   caller reads them, so errors can come then too, also because the transaction has
   closed. A result graph is a graph of ours. Registered functions
   follow the rules of ADR 0098, as in the text of a query.
4. **This evaluation opens no address.** A query whose text has a `SERVICE` runs natively,
   from its text (ADR 0096). A `SERVICE` that a caller put into the algebra raises
   `RuntimeError` at any depth. RDFLib's own graph classes would take a
   `NotImplementedError` as a reason to evaluate the query themselves, and
   then open the address. `FROM` chooses graphs of the dataset; an unknown graph
   is empty, as in ADR 0094. RDFLib's own `Graph` and `Dataset` classes on our store
   evaluate for themselves, except for a query with `FROM`, which our store evaluates.
5. **It is as fast as RDFLib**, not as the native engine. As in ADR 0094, the
   documentation says so and nothing is logged.
6. **Prepared updates stay refused.** RDFLib's evaluation changes a graph step by step.
   All changes or none would need a transaction around it, and rules for `LOAD`. The
   text of an update runs natively, in one step.

Raw EXISTS syntax that a caller puts into the algebra stays refused if it has no
native translation, because RDFLib cannot evaluate it either.

Native same-binary tests precede publication. Vendor evaluator changes require
matching canonical engine source and companion wheels before shared SHACL
integration tests can certify a release pair.

Prepared query blank nodes are binding keys shared by the owned query's BGPs,
including nested EXISTS patterns. A per-invocation lowering context replaces
these keys with fresh native variables; existing projection and join operators
continue to determine which bindings enter each subquery. Fresh names avoid the
complete source variable census, CONSTRUCT template variables and all initial
parameter names. Template blanks, expression constants and constant graph names
are not query binding keys and are never rewritten by this pass.

Source scope metadata retains key types. A Variable and a BNode with the same
spelling are different keys; plain strings and RDF constants do not match either
binding-key type. Absent and explicitly empty scopes remain distinct. The native
boundary requires tagged keys, rejects malformed shapes, and lowers nonmatching
keys to fresh unbound names rather than aliasing user variables. Initial binding
JSON is parsed once and shared between freshness analysis and parameter setup.
