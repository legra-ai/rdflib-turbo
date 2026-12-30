"""Every way to run SPARQL gives one answer: Store, Graph, Dataset, StoreDataset and SHACL.

They prepare a query in two ways, and those have drifted apart before without a message. The random
patterns here always come out the same. DIFFERENT names the forms that differ on purpose.
"""

import random

import pytest
from pyshacl_turbo import validate
from rdflib import SH, URIRef
from rdflib_turbo import Dataset, Graph, Store, StoreDataset

SEED = 20261230
CASES = 300
PREFIX = "PREFIX : <http://e/> "
DATA = """@prefix : <http://e/> .
:a :p 1 ; :q 2 , :b . :b :p 2 , :a ; :r 1 ; a :D . :c :p 3 ; :q 1 . :d :p :c ; :r :a , 3 .
:m a :C ; :q 1 , 3 . :k a :C ; :q 2 ; :r :m . :j :q 2 ; :r 2 ."""
# By name, because some of these classes have the same `__name__`.
OWNERS = {"Store": Store, "Graph": Graph, "Dataset": Dataset, "StoreDataset": StoreDataset}
# The pattern, what Store, SHACL, and Graph with the datasets find, and why.
DIFFERENT = {
    "a condition on an outer variable that a subquery in EXISTS uses but does not return": (
        "?this :p ?o FILTER EXISTS { SELECT ?x { ?x :q ?o FILTER(?o = 1) } }",
        ("a", "", ""),
        "Store answers as SPARQL 1.1 (18.6), SHACL as pySHACL, Graph as RDFLib. See the README.",
    ),
    "the same with NOT EXISTS": (
        "?this :p ?o FILTER NOT EXISTS { SELECT ?x { ?x :q ?o FILTER(?o = 1) } }",
        ("bcd", "abcd", "abcd"),
        "As above. A DELETE in a Store keeps :a.",
    ),
    "an EXISTS on such a variable in the subquery": (
        "?this :p ?o FILTER EXISTS { SELECT ?x { ?x a :C FILTER EXISTS { ?x :q ?o } } }",
        ("abc", "abcd", "abcd"),
        "As above: an EXISTS is a condition.",
    ),
    "a condition on an outer variable that the subquery returns": (
        "?this :p ?o FILTER EXISTS { SELECT ?o { ?x :q ?y FILTER(?o = 1) } }",
        ("a", "a", ""),
        "Graph answers as RDFLib, Store and SHACL as SPARQL 1.1 (18.6). See the README.",
    ),
    "such a condition in an EXISTS that is all there is in another EXISTS": (
        "?this :p ?o FILTER NOT EXISTS { FILTER EXISTS { SELECT ?x { ?x :q ?o FILTER(?o = 1) } } }",
        ("bcd", "abcd", "abcd"),
        "Store answers as SPARQL 1.1. pySHACL and RDFLib find nothing: they lose the subquery, so "
        "the inner EXISTS is always true. SHACL and Graph run it, but its condition has no ?o.",
    ),
    "a count of equal rows of a group inside the subquery": (
        "?this :p ?o FILTER EXISTS { SELECT ?x { ?x :q ?this { SELECT ?x { ?x :q ?z } } } "
        "GROUP BY ?x HAVING(COUNT(*) > 1) }",
        ("b", "b", ""),
        "RDFLib joins a set of rows inside EXISTS, so it counts equal rows once.",
    ),
    "a condition in nested braces on a variable from outside": (
        "?this :p ?o { FILTER(BOUND(?o)) }",
        ("", "", "abcd"),
        "#453: Graph answers as RDFLib, Store as SPARQL 1.1.",
    ),
    "a BIND in nested braces of a variable from outside": (
        "?this :p ?o { BIND(?o AS ?k) } FILTER(BOUND(?k))",
        ("", "", "abcd"),
        "#453: Graph answers as RDFLib, Store as SPARQL 1.1.",
    ),
}


class Patterns:
    """Random patterns around `?this :p ?o`. Conditions only use variables of their own group."""

    def __init__(self):
        self.random = random.Random(SEED)

    def triple(self, subjects, objects):
        choose = self.random.choice
        return f"{choose(subjects)} {choose((':p', ':q', ':q', ':r', ':q+'))} {choose(objects)} ."

    def group(self):
        """Patterns of a subquery that share names with the row outside."""
        names = ("?x", "?x", "?y", "?this", "?o")
        parts = [self.triple(names, (*names, "1", "2", ":a"))]
        kind = self.random.randrange(6)
        if kind == 0:
            parts.append(self.triple(names, names))
        elif kind == 1:
            parts = [f"{{ {parts[0]} }} UNION {{ {self.triple(names, names)} }}"]
        elif kind == 2:
            parts.append(f"OPTIONAL {{ {self.triple(('?x', '?y'), ('?z', '?o'))} }}")
        elif kind == 3:
            parts.append("?x :q ?v . FILTER(?v = 2)")
        elif kind == 4:
            # Without DISTINCT a count can differ on purpose, see DIFFERENT.
            nested = self.triple(("?x",), ("?o", "?this", "?z"))
            parts.append(f"{{ SELECT DISTINCT ?x {{ {nested} }} }}")
        return " ".join(parts)

    def subquery(self):
        returned = self.random.choice(("?x", "?x", "?y", "?x ?y", "?x ?o", "?x ?this"))
        group, count = f"{{ {self.group()} }}", self.random.randrange(3)
        return self.random.choice(
            (
                f"SELECT {returned} {group}",
                f"SELECT DISTINCT {returned} {group}",
                f"SELECT {returned} {group} ORDER BY {returned} LIMIT 1 OFFSET {count % 2}",
                f"SELECT {returned} {group} GROUP BY {returned} HAVING(COUNT(*) > {count})",
                f"SELECT (COUNT(?o) AS ?n) {group} HAVING(COUNT(?o) > {count})",
                f"SELECT (COUNT(*) AS ?n) {group} HAVING(COUNT(*) = {count})",
            )
        )

    def pattern(self):
        exists = f"{self.random.choice(('', 'NOT '))}EXISTS {{ {self.subquery()} }}"
        inner = self.triple(("?this", "?o"), ("?w", "?this", "1", ":a"))
        other = self.triple(("?this",), ("?o", "?w", "2"))
        return "?this :p ?o . " + self.random.choice(
            (
                f"FILTER {exists}",
                f"FILTER {exists}",
                f"FILTER {exists}",
                f"FILTER {exists} OPTIONAL {{ {inner} }}",
                f"OPTIONAL {{ ?this :p ?o FILTER {exists} BIND(1 AS ?hit) }} FILTER(!BOUND(?hit))",
                f"{inner} {other}",
                f"OPTIONAL {{ {inner} BIND(1 AS ?hit) }} FILTER(!BOUND(?hit))",
                f"{{ {inner} }} UNION {{ {other} }}",
            )
        )


def nodes(terms):
    return "".join(sorted({str(term)[-1] for term in terms}))


def loaded(owner):
    data = owner()
    data.parse(data=DATA, format="turtle")
    return data


def found(data, pattern):
    return nodes(row[0] for row in data.query(f"{PREFIX} SELECT ?this {{ {pattern} }}"))


def statements(data):
    return sorted(map(str, data.query("SELECT ?s ?p ?o { ?s ?p ?o }")))


def changed_subjects(rows):
    return "".join(sorted({row.split("/e/")[1][0] for row in rows if "/e/new" in row}))


def left_after(owner, pattern):
    data = loaded(owner)
    data.update(
        f"{PREFIX} DELETE {{ ?this :p ?o }} INSERT {{ ?this :new ?o }} WHERE {{ {pattern} }}"
    )
    return statements(data)


def targets(pattern):
    shapes = f"""@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
        :Shape a sh:NodeShape ; sh:not [ sh:nodeKind sh:IRI ] ; sh:target [ a sh:SPARQLTarget ;
        sh:select '''{PREFIX} SELECT ?this {{ {pattern} }}''' ] ."""
    _, report, _ = validate(
        loaded(Graph), shacl_graph=Graph().parse(data=shapes, format="turtle"), advanced=True
    )
    return nodes(report.objects(None, SH.focusNode))


def test_random_patterns_have_one_answer():
    patterns, owners = Patterns(), {name: loaded(owner) for name, owner in OWNERS.items()}
    drifted = []
    for number in range(CASES):
        pattern = patterns.pattern()
        answers = {name: found(data, pattern) for name, data in owners.items()}
        answers["SHACL"] = targets(pattern)
        if len(set(answers.values())) > 1:
            drifted.append(f"{number}: {pattern}\n    {answers}")
    assert not drifted, "\n".join([f"{len(drifted)} of {CASES} (seed {SEED})", *drifted[:10]])


def test_random_updates_have_one_result():
    patterns, drifted = Patterns(), []
    for number in range(CASES):
        pattern = patterns.pattern()
        results = {name: left_after(owner, pattern) for name, owner in OWNERS.items()}
        if len(set(map(tuple, results.values()))) > 1:
            changed = {name: changed_subjects(rows) for name, rows in results.items()}
            drifted.append(f"{number}: {pattern}\n    subjects changed: {changed}")
    assert not drifted, "\n".join([f"{len(drifted)} of {CASES} (seed {SEED})", *drifted[:10]])


@pytest.mark.parametrize("name", DIFFERENT)
def test_a_difference_on_purpose_is_still_there(name):
    pattern, expected, reason = DIFFERENT[name]
    assert len(set(expected)) > 1
    message = f"{name} no longer differs as listed in DIFFERENT ({reason})"
    for owner in (Graph, Dataset, StoreDataset):
        answers = found(loaded(Store), pattern), targets(pattern), found(loaded(owner), pattern)
        assert answers == expected, message


def test_the_random_patterns_find_something():
    data, patterns = loaded(Graph), Patterns()
    answers = [found(data, patterns.pattern()) for _ in range(CASES)]
    everything = nodes(data.subjects(URIRef("http://e/p")))
    assert sum(answer not in ("", everything) for answer in answers) > CASES // 4
