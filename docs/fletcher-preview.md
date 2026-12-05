# Fletcher performance preview

This alternative rendering uses the same measured values as [Performance](../README.md#performance).
It is a preview; the main Performance page retains the existing charts.
Compare bars within each workload: each group has an independent linear scale
starting at zero. Exact values, units and the original measurement tables remain
available alongside the current charts. Small-input memory costs remain visible.

The website uses `system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`.
These vector images use the macOS system font, San Francisco, with glyph fallback
disabled. Static SVG glyphs cannot switch fonts to match Windows or Linux visitors.
The font binaries are not distributed; only the rendered outlines are retained.

## Load, infer and validate

![Elapsed time; compare bars within each workload](assets/fletcher/pipeline-time-light.svg){.only-light}
![Elapsed time; compare bars within each workload](assets/fletcher/pipeline-time-dark.svg){.only-dark}

![CPU time across all process threads](assets/fletcher/pipeline-cpu-light.svg){.only-light}
![CPU time across all process threads](assets/fletcher/pipeline-cpu-dark.svg){.only-dark}

![Whole-process peak memory, including small-input overhead](assets/fletcher/pipeline-memory-light.svg){.only-light}
![Whole-process peak memory, including small-input overhead](assets/fletcher/pipeline-memory-dark.svg){.only-dark}

## Other recorded workloads

![Recorded graph isomorphism times](assets/fletcher/isomorphism-light.svg){.only-light}
![Recorded graph isomorphism times](assets/fletcher/isomorphism-dark.svg){.only-dark}

![Historical N-Triples times, including the slower turbo release](assets/fletcher/serialization-time-light.svg){.only-light}
![Historical N-Triples times, including the slower turbo release](assets/fletcher/serialization-time-dark.svg){.only-dark}

![Historical N-Triples peak memory](assets/fletcher/serialization-memory-light.svg){.only-light}
![Historical N-Triples peak memory](assets/fletcher/serialization-memory-dark.svg){.only-dark}

## Reproduce the preview

On macOS with Typst 0.15.1 installed:

```sh
uv run --project tools/docs --locked python scripts/fletcher_performance.py
uv run --project tools/docs --locked pytest -q tools/docs/tests
```

The first Typst invocation downloads Fletcher 0.6.0 and its pinned CeTZ/oxifmt
dependencies into the normal Typst package cache. The generator reads the same
authoritative measurement loader as the existing charts. Editable `.typ` sources,
rendered SVGs, unrounded plotted values and file hashes are retained under
`docs/assets/fletcher/`. The temporary font instances are deleted after rendering.
GraphArch publishes the retained SVGs without installing or redistributing fonts.
