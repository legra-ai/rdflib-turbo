# ADR 0084: Place dataset documents and remote JSON-LD contexts like RDFLib

Status: Accepted

## Context

With every turbo import alias on (ADR 0081), `rdflib.Graph()` is native, and
pySHACL 0.40.2's upstream suite exposed two parser differences:

- RDFLib's `Graph.parse` of a TriG or N-Quads document places default-graph
  statements in the Graph and named graphs in their own contexts of the Graph's
  store. The native parser rejected named graphs for every Graph ("Named graphs
  are not allowed"), so `Graph().parse(data=trig_output, format="trig")` of a
  `pyshacl_rules` result failed.
- RDFLib's JSON-LD parser loads a context named by IRI: a string `@context`, a
  string in a context list, `@import`, or a scoped term context. The native
  JSON-LD parser has no document loader and failed with "No LoadDocumentCallback
  has been set to load remote contexts".

## Decision

- Native `load_graph` maps a document's default graph to the Graph's scope and
  keeps named graphs as they are, for every Graph and Dataset. It no longer takes
  an `allow_named_graphs` switch.
- `rdflib_turbo._parsing.references_remote_context` walks the JSON document for
  context references by IRI. Such a document is parsed by RDFLib's JSON-LD plugin
  into the native transaction sink, with the caller's options, public ID and
  system ID. The choice is made from the document before native parsing, never
  as a retry after a native error, as for explicit plugin options (ADR 0071).
  The plugin is RDFLib's installed module, loaded a second time (`_jsonld_parser`), that keeps base directions and
  reports the same losses and errors as the native parser. RDFLib's own stays as it
  is, and so does a parser that the caller registered.
  Documents with only inline contexts, and non-JSON input, stay on the native
  parser, which reports syntax errors.

## Consequences

Remote contexts are fetched by RDFLib, with its network and file behaviour, only
for documents that require them; their statements are added through the
caller's native transaction like any plugin parse.
