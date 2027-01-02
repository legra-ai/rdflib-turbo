# ADR 0096: Ask the endpoints of `SERVICE` before the engine runs

Status: Accepted

## Context

RDFLib 7.6.0 evaluates `SERVICE <endpoint> { P }` once for each solution found before
it. It finds the pattern again with a regular expression, puts the values of the
solution in a `VALUES` clause and joins on nothing else. With `SILENT`, a prefixed name
or a variable it sends no request and drops every solution. `SERVICE` raised an error
here, and `SERVICE SILENT` gave the solutions as if the endpoint had failed.

Our engine has a handler for `SERVICE`. It gets the pattern without the solutions to
join, so that it would fetch everything the endpoint has. The handler would also run
Python, and wait for a server, on the thread that evaluates a query or owns a
transaction.

## Decision

1. **Python sends the requests, before the engine evaluates the statement.** The native
   side says what to ask, Python asks with `urllib`, and the answers become a table
   that the engine's handler reads. An opener or audit hook of the program sees every
   request. No lock of the interpreter is held while a server answers.
2. **The endpoint gets the text of the query.** The parser keeps it, with the prefixes
   and the base that it uses. Nothing is written back from the algebra.
3. **Only solutions that can join are asked for.** For each `SERVICE` we take the part
   of the statement whose solutions its own must join, evaluate it, and send its
   distinct values of the variables that both sides always bind, 100 at a time, in a
   `VALUES` clause after the pattern. If there is no such part, one request asks for
   everything. If the part has no solutions, there is no request. A value or a filter
   narrows the request only if it holds at the place of the `SERVICE` whatever surrounds
   it. A part with `OPTIONAL`, `MINUS`, a limit or the hidden variable of a subquery can
   get other solutions from values outside it, so a wider pattern takes its place. We
   then ask for more, and the join decides.
4. **Batches never change the answer.** `VALUES` joins with the finished solutions of
   the pattern, so `LIMIT`, aggregates and subqueries inside it see all their data. For
   more than 100 values, a pattern with `LIMIT`, `OFFSET`, `RAND`, `NOW`, `BNODE`,
   `SAMPLE` or another part that may differ from one evaluation to the next goes in one
   request without values.
5. **We join the answers ourselves, on all shared variables.** An endpoint that ignores
   `VALUES` therefore gives the same result, and one that refuses it an error. An
   answer that leaves out a variable of the `VALUES` clause is an error.
6. **`SILENT` asks too, and hides only failures of the endpoint.** The solutions then
   stay, without data of the endpoint, as SPARQL says, and a warning goes to the log
   `rdflib_turbo`. Failures are an address that is refused or cannot be used, a status
   other than 200, and an answer that is not valid or nests too deeply. They are named
   by the errors that mean them, in `_silent.py`: `OSError`, `HTTPException`, and those
   for a value that cannot be read. Every other error is raised: a mistake or limit on
   our side, and an exception of the program, for example from a signal handler that
   ends what takes too long.
7. **A variable as endpoint raises `NotImplementedError`**, also with `SILENT`.
8. **A query reads one snapshot.** The solutions that we send and the result come from
   the same state of the graph, whoever writes meanwhile.
9. **An update asks before its transaction opens.** In the transaction we check that
   the endpoints got every value that the graph would now give them, and ask again if
   not, at most five times. If a `SERVICE` depends on what an earlier operation of the
   same request may change, the update raises `NotImplementedError` and changes nothing.
   Inside a transaction of the caller we ask in it, and it stays open meanwhile.
10. **Graphs with N3 formulas (ADR 0094) get the same answers.** The native side reads a
    copy of the facts, in which formulas and variables are blank nodes, and so never go to
    an endpoint. RDFLib's evaluation then gets each table in the place of its `SERVICE`.
    `Memory` has no snapshots: if the graph changed meanwhile, we ask again, at most five
    times.
11. **The one parse that a statement needs anyway finds its `SERVICE`.** The engine then
    evaluates nothing, and `Graph` asks the endpoints. So no keyword is missed, and a
    statement that only has the word in a name or a value is not parsed twice. For
    prepared queries the algebra tells it. Graphs with formulas, where RDFLib parses,
    first search the text and then ask our parser.
12. **Registered functions (ADR 0098) are called natively**, both for the values that an
    endpoint gets and for the result, on the thread of the caller. A statement with a
    `raw=True` function, or any while `CUSTOM_EVALS` has an entry, raises
    `NotImplementedError` before a request: only RDFLib can call those, and it would have
    to do so for the values too.
13. **A prepared query with `SERVICE` runs natively, from its text.** RDFLib's algebra keeps
    the pattern only as the text that a regular expression found. Its algebra is compared
    with that of the text, and a change by a caller raises `NotImplementedError`, because the
    text does not have it. A `SERVICE` that is only in the algebra raises `RuntimeError`.
14. **RDFLib's own graph classes on our store never ask an endpoint themselves.** They take
    a `NotImplementedError` of a query as a reason to evaluate it, so they get a
    `RuntimeError` in its place.

15. **The answers are looked up, not searched.** The engine reads them once and keeps an
    index by the variables that a row shares with them, including those with a value from
    outside the group, so that the time grows with the rows and not with rows times
    answers. Joins without `SERVICE` are as they were.

The low-level `Store` and `Transaction` raise `NotImplementedError` for `SERVICE`, also
with `SILENT`. They sent no requests before either, but hid that with `SILENT`.

## Consequences

- Whoever may run queries can make the process contact other servers. The README says
  how to restrict this.
- Values of the graph go to the endpoint, as with RDFLib. Blank nodes do not: a node of
  ours is never a node of the endpoint.
- Solutions with a blank node among the shared values are never asked for. They cannot
  join, so they also go if the endpoint of a `SERVICE SILENT` would have failed.
- Answers are held in memory. They are read as SPARQL JSON, the only format that is asked
  for. An answer in XML is an error, as in RDFLib.
- The part of a statement before a `SERVICE` is evaluated twice: for the values, and for
  the result.
- On a graph with formulas each `SERVICE` statement copies the whole graph.
