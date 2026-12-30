# ADR 0097: Keep the spelling of language tags

Status: Accepted; the owner approved it on 2026-12-28

Replaces what ADR 0079 (slice 4 and the risk "Language-tag case") and ADR 0086
(point 7) say about the case of language tags.

## Context

`"colour"@en-GB` came back as `"colour"@en-gb`. The storage engine writes a tag in
lower case when it makes a term, and so did our own code around it. Nobody chose
that. RDFLib keeps the tag as written, and compares tags without regard to case.
RDF 1.2 has the same rule: tags are compared without case, and an implementation
may keep the case.

This is how RDFLib 7.6.0 behaves, recorded by running it alone:

- a statement that is added twice, with two spellings, stays one statement with the
  first spelling; after it is removed, it can come back with another one;
- a lookup, `in`, a join, `DISTINCT` and `GROUP BY` ignore the case;
- `lang()` gives the tag as written, and `STRLANG` makes a tag in lower case.

## Decision

1. **The text of a tag is kept, and never compared as text.** `oxrdf::Language`
   holds it. Its `Eq`, `Ord` and `Hash` ignore the case of ASCII letters.
   `clippy.toml` forbids the functions that give the bare text in the crates of
   this repository, so a comparison by accident doesn't pass the lint.
2. **Every statement has its own spelling.** `en-GB` in one statement and `en-gb` in
   another both come back as written.
3. **Ids and keys use lower case.** So lookups, indexes, joins and hashes work as
   before, and a database keeps its format. The capitals travel beside them: inside
   the encoded term for a tag of at most 15 bytes, and as one bit for each letter for
   a longer one. An encoded term stays 40 bytes. Letters after the 56th of a tag come
   back in lower case.
4. **On disk the capitals are the value of the index entry.** That value was always
   empty, and still is for a statement without capitals: "as in the key". It needs no
   new format and no conversion. A release before this one ignores the value, so it
   opens such a database and shows lower case. If it adds a statement that is there
   already, that statement loses its capitals. Nothing else changes.
5. **The first spelling stays.** On disk that needs a look at what is there, before a
   statement with a language tag is added. A database without any capital has no mark
   for them, and then only tags with capitals need that look.
6. **A cache that holds text checks the spelling.** Equal terms may now have different
   text. A cache whose key is a term serves a term only if `same_spelling` holds.
   SHACL paths do that too, so a result shows the spelling of its own statement.
7. **Canonical forms use lower case.** The canonical N-Quads of RDFC-1.0 have tags in
   lower case, so `isomorphic`, `graph_diff` and the labels of `to_canonical_graph` are
   the same for all spellings. The graph that `to_canonical_graph` returns keeps them.
8. **Text decides nothing about identity in a sort order either.** Orders that also
   tell whether two terms are the same, such as the pending rows of inference, compare
   tags without case. In the order of texts, `"x"@de` lies between `"x"@EN` and
   `"x"@en`, so equal terms are not neighbours there: they are made one before such a
   sort, never after it. Of several values of a SHACL path, the first one stays, as in
   pySHACL. Of those at one distance in `sh:zeroOrMorePath` and `sh:oneOrMorePath`,
   where pySHACL has no fixed choice, the first one in the order of texts stays.

## Consequences

- N-Triples and N-Quads keep the tag too. Our line codec writes the canonical form,
  with tags in lower case, so the writer puts the capitals back.
- RDFLib shows one spelling for all equal literals when it searches by predicate,
  because its index has one key for them. That is an effect of its indexes and no
  rule. We show what each statement has. The README lists it.
- Statements without a language tag take the same path as before.

## Alternatives

- **One spelling for each tag in a store.** Smaller, but the spelling of a statement
  would depend on what else is in the store.
- **Lower case on disk only.** Then a graph in memory and one on disk would differ.
- **The spelling in the keys.** Equal statements would have different keys, so every
  lookup would have to try all spellings, and old databases would need a conversion.
