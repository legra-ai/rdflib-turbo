"""Reproduce the rdf:HTML strict-parse corpus from html5rdf itself.

RDFLib converts an rdf:HTML literal only when html5rdf's strict fragment
parser raises no ParseError (rdflib.term._parse_html). The native engine
decides this without Python; this corpus is its differential oracle.

Run with native uv: `uv run --locked python -I scripts/generate_html_literal_corpus.py`.
--check never writes files and fails when a fixture differs.
"""

import argparse
import importlib.metadata
import random
import sys
from pathlib import Path

import html5rdf
from html5rdf import treebuilders
from html5rdf.constants import entities
from html5rdf.html5parser import ParseError

FIXTURES = Path(__file__).resolve().parents[1] / "crates/engine/tests/fixtures"
CORPUS = FIXTURES / "html_literal_strict.tsv"
ENTITIES = FIXTURES / "html5rdf_entities.tsv"

HANDWRITTEN = [
    "",
    " ",
    "\n",
    "text",
    "a & b",
    "a &amp; b",
    "&amp",
    "&ampx",
    "&notit;",
    "&notin;",
    "&#65;",
    "&#x41;",
    "&#0;",
    "&#x110000;",
    "&#128;",
    "&#xD800;",
    "&#;",
    "&#x;",
    "&bogus;",
    "&lt",
    "&;",
    "&",
    "a < b",
    "<",
    "<1",
    ">",
    "<b>",
    "<b></b>",
    "<b>x</b>",
    "<p>Hello</p>",
    "<p>Hello",
    "</p>",
    "</b>",
    "<i><b>x</i></b>",
    "<br>",
    "<br/>",
    "</br>",
    "<img src=x />",
    "<div/>",
    "<p><div>a</div></p>",
    "<p>a<p>b",
    "<ul><li>a<li>b</ul>",
    "<dl><dt>a<dd>b</dl>",
    "<table><tr><td>a</td></tr></table>",
    "<table><td>a</td></table>",
    "<table>a</table>",
    "<select><option>a</option></select>",
    "<a><a>x</a></a>",
    "<b id=1 id=2>x</b>",
    '<b x="1"y="2">x</b>',
    "<b x=1>x</b x=1>",
    "<b>x</b/>",
    '<b x=a"b>y</b>',
    "<b x=a=b>y</b>",
    "<!-- c -->",
    "<!-- c",
    "<!-- c --!>",
    "<!---->",
    "<!-->",
    "<!-- a -- b -->",
    "<!--a--->",
    "<!x>",
    "<?php x ?>",
    "<!DOCTYPE html>",
    "<html>",
    "</html>",
    "<p><!--c--></html>",
    "<body>a</body>",
    "<script>a</script>",
    "<script>a",
    "<script><!--<script>x</script>--></script>",
    "<style>a",
    "<textarea>a",
    "<plaintext>a",
    "<form><form></form></form>",
    "<h1><h2>a</h2></h1>",
    "<svg><circle/></svg>",
    "<svg><foreignObject><p>a</p></foreignObject></svg>",
    "<svg><p>a</p></svg>",
    '<math><annotation-xml encoding="text/html"><p>a</p></annotation-xml></math>',
    "<svg><![CDATA[a]]></svg>",
    "<![CDATA[a]]>",
    "<template><td>a</td></template>",
    "<rb>a</rb>",
    "<optgroup>a",
    "<option>",
    "<isindex></isindex>",
    "<image src=x>",
    "<b><b><b><b>x</b></b></b></b>",
    "<b>1<i>2</b>3</i>",
    "<p x=1/>y",
    "a\x00b",
    "a\x01b",
    "a\x0bb",
    "a\x0cb",
    "a\x7fb",
    "a\x80b",
    "a\ufdd0b",
    "a\uffffb",
    "a\U0001ffffb",
    "a\rb",
    "a\r\nb",
    "\ufeffa",
    "é",
    "😀",
    "&#x80;",
    "&#x9F;",
    "&#xFFFE;",
    "&#13;",
    "&#9;",
    "&#99999999999;",
    '<a href="?a=1&b=2">x</a>',
    '<a href="?a=1&copy=2">x</a>',
]

# Structural fragments drawn from html5rdf's element categories.
TAGS = (
    "a b i p div span table tr td th tbody thead caption col colgroup select option optgroup"
    " li ul ol dl dt dd form button h1 h2 pre textarea title script style svg math mi mtext"
    " foreignObject desc template rb rt rp rtc ruby html body head frameset frame iframe"
    " noscript nobr em font marquee object applet input br img hr image isindex area embed"
    " param source track wbr keygen menu menuitem details summary main nav section"
).split()
EXTRA_PIECES = [
    "x",
    " ",
    "&amp;",
    "<!--c-->",
    "<br/>",
    "<p/>",
    "<svg/>",
    "<![CDATA[z]]>",
    "<input type=hidden>",
    "<font color=red>",
]
NESTED_HTML = (
    "a b i em strong span div p ul ol li dl dt dd table caption colgroup col tbody thead tfoot"
    " tr td th select option optgroup form button pre listing h1 h3 nobr font marquee object"
    " applet ruby rp rt rb rtc template noscript label details summary section main nav dialog"
    " menu svg math"
).split()
NESTED_SVG = "g circle foreignObject foreignobject desc title text tspan clipPath".split()
NESTED_MATH = "mi mo mtext annotation-xml mrow".split()
VOID = [
    "br",
    "img",
    "hr",
    "input",
    "wbr",
    "col",
    "meta",
    "link",
    "area",
    "param",
    "source",
    "track",
]
LEAVES = [
    "x",
    " ",
    "&amp;",
    "<!--c-->",
    "&lt;",
    "&#65;",
    "<br/>",
    '<img src=a alt="b&amp;c">',
    "<input type=hidden>",
    "<svg/>",
    "<math/>",
    "<![CDATA[q]]>",
    "<script>if(a<b)x</script>",
    "<script><!--<script>x</script>--></script>",
    "<style>p{}</style>",
    "<title>&amp;t</title>",
    "<textarea>\nz</textarea>",
    "\n",
    "<font color=red>r</font>",
]
ATTRIBUTES = ["", "", " id=x", " class='c d'", " encoding=text/html", ' data-a="&quot;"']
ATOMS = [
    "<",
    ">",
    "/",
    "!",
    "-",
    "--",
    "&",
    "#",
    "x",
    ";",
    "=",
    "'",
    '"',
    "`",
    " ",
    "\n",
    "\t",
    "\r",
    "a",
    "b",
    "p",
    "B",
    "1",
    "amp",
    "amp;",
    "lt",
    "notin;",
    "not",
    "#x41;",
    "#65",
    "script",
    "</script>",
    "<script>",
    "style",
    "svg",
    "math",
    "[CDATA[",
    "]]>",
    "?",
    "<!--",
    "-->",
    "td",
    "tr",
    "table",
    "select",
    "option",
    "é",
    "\u00a0",
    "\x0c",
]


def parses_strictly(lexical):
    parser = html5rdf.HTMLParser(tree=treebuilders.getTreeBuilder("dom"), strict=True)
    try:
        parser.parseFragment(lexical)
    except ParseError:
        return False
    return True


def tag_sequences(rng):
    pieces = [f"<{tag}>" for tag in TAGS] + [f"</{tag}>" for tag in TAGS] + EXTRA_PIECES
    rows = set()
    while len(rows) < 6000:
        rows.add("".join(rng.choice(pieces) for _ in range(rng.choice((1, 2, 2, 3, 3, 4, 5)))))
    return rows


def nested(rng, depth, namespace="html"):
    if depth == 0 or rng.random() < 0.3:
        return "<" + rng.choice(VOID) + ">" if rng.random() < 0.25 else rng.choice(LEAVES)
    pool = {"html": NESTED_HTML, "svg": NESTED_SVG, "math": NESTED_MATH}[namespace]
    tag = rng.choice(pool)
    inner = namespace
    if tag in ("svg", "math"):
        inner = tag
    elif (namespace == "svg" and tag.lower() in ("foreignobject", "desc", "title")) or (
        namespace == "math" and tag in ("mi", "mo", "mtext")
    ):
        inner = "html"
    attributes = rng.choice(ATTRIBUTES)
    children = "".join(nested(rng, depth - 1, inner) for _ in range(rng.choice((0, 1, 2, 3))))
    close = "" if rng.random() < 0.08 else f"</{tag}>"
    return f"<{tag}{attributes}>{children}{close}"


def nested_trees(rng):
    rows = set()
    while len(rows) < 5000:
        count = rng.choice((1, 1, 2))
        rows.add("".join(nested(rng, rng.choice((1, 2, 3, 4))) for _ in range(count)))
    return rows


def character_soup(rng):
    rows = set()
    while len(rows) < 5000:
        rows.add("".join(rng.choice(ATOMS) for _ in range(rng.randint(1, 9))))
    return rows


def corpus():
    rows = list(dict.fromkeys(HANDWRITTEN))
    seen = set(rows)
    for generate, seed in ((tag_sequences, 7), (nested_trees, 11), (character_soup, 5)):
        for lexical in sorted(generate(random.Random(seed)) - seen):
            seen.add(lexical)
            rows.append(lexical)
    version = importlib.metadata.version("html5rdf")
    lines = [
        f"# html5rdf {version} HTMLParser(dom, strict=True).parseFragment (div), as RDFLib.",
        "# Generated by scripts/generate_html_literal_corpus.py; do not edit.",
        "# strict(1 parses, 0 raises ParseError)\tlexical form (UTF-8 hex)",
    ]
    lines += [f"{int(parses_strictly(row))}\t{row.encode().hex()}" for row in rows]
    return "\n".join(lines) + "\n"


def entity_table():
    lines = ["# html5rdf.constants.entities: name\tcode points (decimal)"]
    for name, text in entities.items():
        lines.append(f"{name}\t{' '.join(str(ord(character)) for character in text)}")
    return "\n".join(lines) + "\n"


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument("--check", action="store_true")
    check = arguments.parse_args().check
    stale = []
    for path, text in ((CORPUS, corpus()), (ENTITIES, entity_table())):
        if check:
            if not path.exists() or path.read_text(encoding="utf-8") != text:
                stale.append(path.name)
        else:
            path.write_text(text, encoding="utf-8")
    if stale:
        print("stale fixtures: " + ", ".join(stale), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
