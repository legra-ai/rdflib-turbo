#import "@preview/fletcher:0.6.0": diagram, node
#set page(width: 680pt, height: auto, margin: 22pt, fill: rgb("#101827"))
#set text(font: "SF NS", fallback: false, size: 10pt, fill: rgb("#e2e8f0"))
#set par(leading: 5pt)
#text(size: 19pt, weight: "bold", "Load → infer → validate — peak memory")
#v(7pt)
#text(fill: rgb("#a9b8cb"), "Whole-process peak memory, including imports and retained results.")
#v(9pt)
#text(size: 9pt, fill: rgb("#a9b8cb"), "MiB · Lower is better · Independent linear axes from zero")
#v(8pt)
#text(weight: "bold", "RDFS · 100 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 221.23172103pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "61.46"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "83.34"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "OWL-RL · 100 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 218.65675089pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "61.64"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "84.57"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "RDFS · 1,000 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 231.15815020pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "66.97"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "86.92"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "OWL-RL · 1,000 nodes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Original Python packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 231.70040307pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "68.11"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "88.19"),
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
  text(weight: "bold", "133.12"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 287.40242972pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "127.53"),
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
  text(weight: "bold", "142.30"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "Turbo packages"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 252.27834203pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "119.67"),
)
#v(1pt)
#v(5pt)
#text(size: 8pt, fill: rgb("#a9b8cb"), "Exact values and benchmark provenance remain in the adjacent tables.")
