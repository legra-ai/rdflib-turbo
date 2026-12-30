# ADR 0098: Call the functions that a program registers with RDFLib

Status: Accepted, 2026-12-29

## Context

RDFLib keeps functions for SPARQL in one table for the whole process
(`register_custom_function`, `custom_function`). The native evaluator never read it. A call
was an error in the expression, without a message: a `FILTER` lost all rows.

## Decision

1. **The native evaluation calls ordinary functions.** The table is read for each statement and
   again at each call. Only its
   names are kept, for as long as it is equal to the copy that they came from. So prepared queries and
   compiled shapes see a later registration too.
2. **Statements without functions pay nothing.** If the table has only RDFLib's own casts, the
   statement runs as before. Otherwise the GIL is taken for a call only.
3. **Calls run on the thread of the caller.** An explicit transaction has its own native thread. It
   sends each call back over a channel and waits. The caller holds the connection meanwhile, so a
   function that uses the same transaction gets an error instead of waiting forever.
4. **Errors are those of RDFLib.** `SPARQLError` and `TypeError` are errors in the expression.
   Another exception stops the evaluation and reaches the caller unchanged. An update is then undone.
   The evaluation looks for a stop only when it reads data, so each operation checks again at its
   end, before a commit.
5. **A Python value becomes `Literal(value)`, with one warning for each function.** RDFLib puts the
   value itself in a row, but native rows hold RDF terms only. Its documentation asks for a term.
6. **An argument with an error isn't passed.** SPARQL 1.1, section 17.2, makes the call an error.
   RDFLib passes the exception object, which is a bug.
7. **RDFLib's casts are in the same table.** A replaced cast is called, a removed one is an error.
8. **A prepared query with a function is evaluated by RDFLib (ADR 0046), by the same rules.** Both
   evaluations call a function through `_functions._value`. For RDFLib's, the evaluation's own copy
   of the algebra gets our call in place of RDFLib's. Points 4 to 6 hold, also for a `KeyError`.
9. **SPARQL in shapes calls the functions.** The compiled shapes list the names that their queries
   call and don't declare. Only if there are some is the table read, once for each evaluation. The
   functions are not a host for extensions: they get no copy of the data, and inference stays native.
   A function declared in the shapes graph comes first. A `raw=True` function is an error.
   Functions of `add_shacl_function` are not known to SPARQL: pySHACL's changelog promises them for
   rules and node expressions, and binds only `sh:SPARQLFunction` and `sh:JSFunction` to SPARQL. What
   else the shapes contain makes no difference. A name that nobody has gives one warning.
10. **`raw=True` and `CUSTOM_EVALS` need RDFLib's engine.** They work on its expressions and its
   algebra. Such a statement goes to the processors of ADR 0094, on the native graph.

## Consequences

- `spargebra` has `visit_called_functions`, which lists each kind of expression without a wildcard.
- The number and order of calls aren't promised: the optimizer decides them.
- `CUSTOM_EVALS` has no effect on shapes. An installed package can fill it, so an error for each
  shape with SPARQL would stop programs that never asked for it.
- Rules on a `NativeDataset` now read it under a read lock. A function may read the dataset, and the
  commit still fails if the data changed.
