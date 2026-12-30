# ADR 0100: Evaluate GRAPH groups per named graph

Status: Accepted.

## Context

SPARQL 1.1 (section 18.6) evaluates the group of `GRAPH ?g { ... }` once for each
named graph, and joins the rows with the graph name afterwards. The upstream
optimizer has no such operator: it writes `?g` into every triple pattern of the
group. One index scan then answers all graphs, but the result differs if the group
contains MINUS, DISTINCT, LIMIT, OFFSET or an aggregate, uses `?g` itself, or
has parts without a triple pattern, such as VALUES. RDFLib follows the standard here.

## Decision

- The optimizer keeps writing the graph name into the patterns for the groups where
  that gives the same rows. `sparopt/src/graph_scope.rs` lists these forms. A form
  that is not in the list is not assumed to be safe.
- All other groups become a `PerGraph` operator. It evaluates the group for one named
  graph at a time, or only for the graph that the row already names. The graph in use
  is kept beside the rows, so MINUS, DISTINCT and FILTER don't see it.
- What a group remembers between its rows, such as the right side of a MINUS, counts only
  for the graph that it was read from.
- Rows that need no triple of the graph require that the graph exists. `GRAPH <x>`
  has no rows if the dataset has no graph `<x>`.
- RDFLib's order evaluates OPTIONAL and EXISTS again without a part of the row. If the graph
  name is in the patterns, that part keeps it.
- While variables are given (ADR 0045), the check for `GRAPH <x>` is a filter and not a
  join. A join would bring back a given value that a subquery left out.
- A filter `?g = <x>` outside the group selects that graph before it is read.
  Prepared queries and queries with given values don't do this, because `?g` can have a
  given value there.
- `FROM NAMED <x>` written twice names one graph.
- What is inside SERVICE is sent to the endpoint without the graph in use, because the
  endpoint evaluates it against its own dataset. A `GRAPH ?g` group in it is sent whole.

## Consequences

`GRAPH ?g { ... FILTER(?g = <x>) }` has no rows, because `?g` has no value inside the
group. The filter belongs after the closing brace.

A `PerGraph` group costs one evaluation for each named graph. It holds the rows of
one graph at a time and stops when no more rows are asked for.

The feature `per-graph-only` of sparopt turns the list off, for tests: both ways must
give the same rows.
