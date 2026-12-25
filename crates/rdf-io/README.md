# turbo-rdf-io

Reads and writes RDF documents for the store (ADR 0093). Everything else in
this repository names a syntax with `RdfSyntax` and never sees a parser.

- `DocumentParser` hands each statement to the caller as a borrowed quad of the
  store's own terms and returns the prefixes the document declares.
- `DocumentWriter` writes quads as one document.

The codecs (`rdf-line-codec` and its siblings) do the work. Their term model
treats `"a"` and `"a"^^xsd:string` as one term; RDFLib does not. The bridge
carries the difference beside the term, in both directions, so callers never
compare or deduplicate in codec terms.

The codecs are asynchronous. A document in memory is always ready, so the
calling thread polls them to completion: there is no runtime, no thread switch
and no Python lock involved.

`n3.rs` is the only user of Oxigraph's N3 parser, until a codec reads N3.
