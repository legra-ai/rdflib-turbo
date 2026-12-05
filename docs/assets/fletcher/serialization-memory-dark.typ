#import "@preview/fletcher:0.6.0": diagram, node
#set page(width: 680pt, height: auto, margin: 22pt, fill: rgb("#101827"))
#set text(font: "SF NS", fallback: false, size: 10pt, fill: rgb("#e2e8f0"))
#set par(leading: 5pt)
#text(size: 19pt, weight: "bold", "N-Triples serialization — memory")
#v(7pt)
#text(fill: rgb("#a9b8cb"), "100,000 triples; original, earlier turbo release and candidate build.")
#v(9pt)
#text(size: 9pt, fill: rgb("#a9b8cb"), "MB (decimal) · Lower is better · Independent linear axes from zero")
#v(8pt)
#text(weight: "bold", "Text (str)")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "rdflib 7.6.0"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "339.09"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "rdflib-turbo 0.2.0a14"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 260.50056773pt, height: 12pt, inset: 0pt, fill: rgb("#fbbf24")),
  )],
  text(weight: "bold", "294.45"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "rdflib-turbo 0.2.0a15 unreleased candidate"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 257.08694707pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "290.59"),
)
#v(1pt)
#v(5pt)
#text(weight: "bold", "UTF-8 bytes")
#v(5pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "rdflib 7.6.0"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 300.00000000pt, height: 12pt, inset: 0pt, fill: rgb("#94a3b8")),
  )],
  text(weight: "bold", "301.22"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "rdflib-turbo 0.2.0a14"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 261.49850422pt, height: 12pt, inset: 0pt, fill: rgb("#fbbf24")),
  )],
  text(weight: "bold", "262.56"),
)
#v(1pt)
#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,
  text(size: 9pt, fill: rgb("#a9b8cb"), "rdflib-turbo 0.2.0a15 unreleased candidate"),
  box(width: 310pt, height: 14pt)[#diagram(
    spacing: 1pt, axes: (ltr, btt), node-stroke: none,
    node((0, 0), [], width: 256.23606201pt, height: 12pt, inset: 0pt, fill: rgb("#2dd4bf")),
  )],
  text(weight: "bold", "257.28"),
)
#v(1pt)
#v(5pt)
#text(size: 8pt, fill: rgb("#a9b8cb"), "Exact values and benchmark provenance remain in the adjacent tables.")
