#import "@preview/fletcher:0.6.0": diagram, node
#set page(width: 680pt, height: auto, margin: 22pt, fill: rgb("#ffffff"))
#set text(font: "SF NS", fallback: false, size: 10pt, fill: rgb("#172b40"))
#set par(leading: 5pt)
#text(size: 19pt, weight: "bold", "Graph isomorphism")
#v(7pt)
#text(fill: rgb("#52667a"), "Time to compare equivalent graphs; each case has its own linear axis.")
#v(9pt)
#text(size: 9pt, fill: rgb("#52667a"), "milliseconds · Lower is better · Independent linear axes from zero")
#v(8pt)
#text(weight: "bold", "300 blank-node records")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "RDFLib 7.6.0"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#64748b")),
  )],
  text(weight: "bold", "1,369.79"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "Turbo local build"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 0.85852576pt, height: 12pt, inset: 0pt, fill: rgb("#0f766e")),
  )],
  text(weight: "bold", "3.92"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "20 RDF lists of 25 cells")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "RDFLib 7.6.0"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#64748b")),
  )],
  text(weight: "bold", "2,761.03"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "Turbo local build"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 0.54979482pt, height: 12pt, inset: 0pt, fill: rgb("#0f766e")),
  )],
  text(weight: "bold", "5.06"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "3 unanchored 4-node rings")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "RDFLib 7.6.0"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#64748b")),
  )],
  text(weight: "bold", "65.13"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "Turbo local build"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 1.47397513pt, height: 12pt, inset: 0pt, fill: rgb("#0f766e")),
  )],
  text(weight: "bold", "0.32"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "Ground triples only")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "RDFLib 7.6.0"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#64748b")),
  )],
  text(weight: "bold", "146.81"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#52667a"), "Turbo local build"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 167.68612492pt, height: 12pt, inset: 0pt, fill: rgb("#0f766e")),
  )],
  text(weight: "bold", "82.06"),
)
#v(1pt)
#v(5pt)
#text(size: 8pt, fill: rgb("#52667a"), "Exact values and benchmark provenance remain in the adjacent tables.")
