# ADR 0101: Read the documents of `LOAD` with `Graph.parse`

Status: Accepted

## Context

RDFLib 7.6.0 carries out `LOAD <address>` with `graph.parse`, trying Turtle,
RDF/XML, N3 and N-Triples in this order and asking for the address again each
time. It reads web addresses and local files, and relative addresses against the
working directory. The engine has no HTTP client, so `LOAD` raised an error here.

A client inside the engine would read other formats than `parse`, and would pass
by the URL opener and the audit hooks with which RDFLib's security documentation
restricts access. A handler that the engine calls during an update would run
Python on the thread that owns the transaction.

## Decision

1. **`LOAD` reads through RDFLib's input sources and our own `parse`**, with
   RDFLib's formats, order, requests and error text. The engine reads nothing.
   `rdflib.plugins.sparql.SPARQL_LOAD_GRAPHS`, a URL opener that the program
   installs, and audit hooks work as they do with RDFLib.
2. **Documents are fetched and checked before the transaction opens**, each into
   a graph of its own. No transaction waits for a server unless the caller opened
   it. A document that cannot be read therefore never leaves half its statements.
3. **The request stays one transaction.** The engine runs the operations before, between
   and after the `LOAD`s in parts (`update_part`), and the documents go in at their
   place. If anything fails, nothing of the request remains. `SILENT` hides that an
   address or its document cannot be read, also because it nests too deeply, and logs a
   warning. As in ADR 0096, every other error is raised. It is raised at once, also
   without `SILENT`: RDFLib tries the next format after any error, and hides every error
   with `SILENT`, so a program could not end a `LOAD` with an exception.
4. **The one parse that an update needs anyway finds its `LOAD`s.** The engine then
   changes nothing and says what the request needs, also whether it has `SERVICE`.
5. A `LOAD` that names a graph needs a dataset, as in RDFLib.
6. **Graphs with N3 formulas (ADR 0094) behave the same.** RDFLib evaluates the other
   operations there. All documents are read before the first change, and an error undoes
   the whole request: a journal takes back what it did, because `Memory` has no
   transactions. If a document brings the first formula, the graph moves to `Memory` first
   and the request then runs there.
7. **Registered functions (ADR 0098) work in every part of the request.** If it calls a
   `raw=True` function, or `CUSTOM_EVALS` has an entry, RDFLib evaluates the operations and
   the documents still come in through our `parse`, read and checked before the transaction.

The low-level `Store` and `Transaction` raise `NotImplementedError` for `LOAD`, also with
`SILENT`. They have no RDFLib input sources.

## Consequences

- An update can read local files and contact servers with the rights of the
  process. The README says how to restrict this.
- A document is held in memory and parsed twice.
- After an RDF/XML document RDFLib keeps statements of its attempt to read the
  document as Turtle, and after a failure those before the error. We keep neither.
