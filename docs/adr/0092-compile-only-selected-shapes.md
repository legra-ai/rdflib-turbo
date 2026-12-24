# ADR 0092: Compile only the shapes that `use_shapes` selects

Status: Accepted

## Context

pySHACL 0.40.2 documents `use_shapes` as validating with only the listed shapes.
It loads those shapes and the blank-node shapes they contain
(`ShapesGraph._build_node_shape_cache_from_list`), and each constraint skips a
reference to any other named shape (`is_filtered_out_shape`). The native engine
compiled the whole shapes graph and used the selection only to choose which
shapes start validation. It therefore reported violations of shapes the caller
had left out, and failed on malformed shapes the caller had not selected. The
SHACL specification does not define validation against a subset of a shapes graph.

## Decision

- A program can be compiled for a selection. It contains the selected shapes and
  every blank-node shape reachable from them through blank nodes.
- A reference to a named shape outside the selection is skipped. `sh:and`,
  `sh:or` and `sh:xone` evaluate their remaining members, and are dropped when
  none remain. `sh:closed` ignores a skipped property shape's path, and a skipped
  shape is no sibling for `sh:qualifiedValueShapesDisjoint`.
- Shapes outside the selection are not read, so they cannot fail to load.
- A selected shape without any triples is a shape load error.
- Selected shapes run in the caller's order.
- Shapes named by a rule's `sh:condition`, by `sh:filterShape`, or by a
  conditional shape are compiled even when not selected, because the rule,
  expression or condition has no meaning without them. pySHACL fails on these.
- `CompiledShapes.select` compiles a selection from the retained shapes source.
- `Options::use_shapes` still only chooses the shapes that start validation;
  it does not limit the references of a program compiled without a selection.

## Consequences

`use_shapes` gives pySHACL's results. A new selection on a prepared program
costs one compilation of the selected shapes.
