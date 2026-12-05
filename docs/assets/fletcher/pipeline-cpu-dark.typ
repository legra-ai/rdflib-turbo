#import "@preview/fletcher:0.6.0": diagram, node
#set page(width: 680pt, height: auto, margin: 22pt, fill: rgb("#101827"))
#set text(font: "SF NS", fallback: false, size: 10pt, fill: rgb("#e2e8f0"))
#set par(leading: 5pt)
#text(size: 19pt, weight: "bold", "Load → infer → validate — CPU time")
#v(7pt)
#text(fill: rgb("#a9b8cb"), "CPU time across all process threads for the same operation.")
#v(9pt)
#text(size: 9pt, fill: rgb("#a9b8cb"), "CPU milliseconds · Lower is better · Independent linear axes from zero")
#v(8pt)
#text(weight: "bold", "RDFS · 100 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "58.34"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 38.64835930pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "7.52"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "OWL-RL · 100 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "136.15"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 37.70225192pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "17.11"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "RDFS · 1,000 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "591.59"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 25.81491011pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "50.91"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "OWL-RL · 1,000 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "929.39"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 33.81021246pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "104.74"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "RDFS · 10,000 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "16,377.42"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 10.01319870pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "546.63"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "OWL-RL · 10,000 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "9,226.24"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 42.32751078pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "1,301.75"),
)
#v(1pt)
#v(5pt)
#text(size: 8pt, fill: rgb("#a9b8cb"), "Exact values and benchmark provenance remain in the adjacent tables.")
