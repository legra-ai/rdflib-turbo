"""A rule can say something about a literal, such as ``"x" a ex:Known``.

Such a fact counts for the later rules and for validation, as in pySHACL, whatever kind of rule
gives it. It isn't RDF, so the caller's graph and the result of ``shacl_rules`` don't get it
(pyshacl-turbo's ADR 0021): a warning for each rule says so.
"""

import importlib.util
import logging
import random
import subprocess
import sys

import pyshacl
import pyshacl_turbo
import pytest
import rdflib
import rdflib_turbo
from rdflib import RDF, Literal, URIRef
from rdflib.namespace import SH

LOGGER = "rdflib_turbo.shacl"
EX = rdflib.Namespace("http://example.org/")
PREFIXES = """@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
"""
DATA = (
    PREFIXES
    + """ex:a ex:p "x", "x"@en, "x"@nl, "1"^^xsd:integer, "01"^^xsd:integer, ex:b .
ex:Known rdfs:subClassOf ex:Any ."""
)
VALUES = "ex:R{0} a sh:NodeShape ; sh:order {0} ; sh:targetObjectsOf ex:p ; sh:rule [ {1} ] .\n"
TRIPLE = (
    "a sh:TripleRule ; sh:subject sh:this ; sh:predicate {predicate} ; sh:object {object} {more}"
)
SPARQL = (
    'a sh:SPARQLRule ; sh:construct "CONSTRUCT {{ $this <{predicate}> <{object}> }} WHERE {{ }}" '
    "{more}"
)
KNOWN = {"predicate": RDF.type, "object": EX.Known}
KINDS = ["triple", "sparql"]
HAS_ENGINE = importlib.util.find_spec("pyduktape2") is not None


def rule(kind, order=1, more="", **terms):
    terms = {**KNOWN, **terms}
    if kind == "triple":
        terms = {name: term.n3() for name, term in terms.items()}
        return VALUES.format(order, TRIPLE.format(more=more, **terms))
    return VALUES.format(order, SPARQL.format(more=more, **terms))


CLASS = "ex:S a sh:NodeShape ; sh:targetClass ex:Known ; "
# What sees that "x" is an ex:Known, and how many values of ex:p it finds.
SEES = {
    "target class": CLASS + "sh:nodeKind sh:IRI .",
    "target subclass": CLASS.replace("ex:Known", "ex:Any") + "sh:nodeKind sh:IRI .",
    "implicit class": "ex:Known a rdfs:Class, sh:NodeShape ; sh:nodeKind sh:IRI .",
    "sh:class": """ex:S a sh:NodeShape ; sh:targetObjectsOf ex:p ;
        sh:not [ a sh:NodeShape ; sh:class ex:Known ] .""",
    "sh:property": """ex:S a sh:NodeShape ; sh:targetObjectsOf ex:p ;
        sh:property [ sh:path rdf:type ; sh:maxCount 0 ] .""",
    "path": """ex:S a sh:NodeShape ; sh:targetNode ex:a ;
        sh:property [ sh:path ( ex:p rdf:type ) ; sh:maxCount 0 ] .""",
    "inverse path": """ex:S a sh:NodeShape ; sh:targetNode ex:Known ;
        sh:property [ sh:path [ sh:inversePath rdf:type ] ; sh:nodeKind sh:IRI ] .""",
    "sh:sparql": """ex:S a sh:NodeShape ; sh:targetNode ex:a ; sh:sparql [ sh:select
        "SELECT $this ?value WHERE { $this ?p ?value . ?value a <http://example.org/Known> }" ] .""",
    "target in SPARQL": """ex:S a sh:NodeShape ; sh:nodeKind sh:IRI ; sh:target [
        a sh:SPARQLTarget ; sh:select "SELECT ?this WHERE { ?this a <http://example.org/Known> }" ] .""",
    "subjects": """ex:S a sh:NodeShape ; sh:targetSubjectsOf rdf:type ; sh:nodeKind sh:IRI ;
        sh:property [ sh:path rdf:type ; sh:maxCount 1 ] .""",
    "node": """ex:S a sh:NodeShape ; sh:targetNode "x" , "x"@en , "1"^^xsd:integer ;
        sh:property [ sh:path rdf:type ; sh:maxCount 0 ] .""",
}


def text(source):
    return source


def original(source):
    # RDFLib would read "01"^^xsd:integer as "1"^^xsd:integer, and then they are one value. This
    # is for each read, as pySHACL switches it on again after a call.
    with pytest.MonkeyPatch.context() as patch:
        patch.setattr(rdflib, "NORMALIZE_LITERALS", False)
        return rdflib.Graph().parse(data=source, format="turtle")


def turbo(source):
    return rdflib_turbo.Graph().parse(data=source, format="turtle")


def store(source):
    return rdflib_turbo.Graph(store="Store").parse(data=source, format="turtle")


def dataset(source):
    graph = rdflib_turbo.Dataset(default_union=True)
    graph.graph(EX.named).parse(data=source, format="turtle")
    return graph


READS = [text, original, turbo, dataset]


def run(package, shapes, data=DATA, read=original, function="validate", **options):
    result = getattr(package, function)(
        read(data),
        shacl_graph=PREFIXES + shapes,
        data_graph_format="turtle",
        shacl_graph_format="turtle",
        **{"advanced": True, **options},
    )
    return summary(result) if function == "validate" else result


def summary(result):
    conforms, report, _ = result
    found = [
        tuple(report.value(node, name) for name in (SH.focusNode, SH.value))
        for node in report.subjects(RDF.type, SH.ValidationResult)
    ]
    return conforms, sorted(found, key=repr)


def same(shapes, **options):
    read = options.pop("read", original)
    expected = run(pyshacl, shapes, **options)
    assert run(pyshacl_turbo, shapes, read=read, **options) == expected
    return expected


@pytest.fixture
def left_out(caplog):
    caplog.set_level(logging.WARNING, logger=LOGGER)

    def take():
        found = [r.getMessage() for r in caplog.records if r.name == LOGGER]
        caplog.clear()
        return found

    return take


@pytest.mark.parametrize("read", READS)
@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("seen", SEES)
def test_validation_uses_the_fact(seen, kind, read, left_out):
    conforms, results = same(rule(kind) + SEES[seen], read=read)
    assert not conforms
    assert results
    # The report is right and no graph is given back, so there is nothing to say.
    assert left_out() == []


@pytest.mark.parametrize("inference", [None, "rdfs"])
@pytest.mark.parametrize("inplace", [False, True])
@pytest.mark.parametrize("seen", ["target class", "sh:property", "sh:sparql"])
def test_with_inference_and_inplace(seen, inplace, inference):
    shapes = rule("sparql") + SEES[seen]
    assert not same(shapes, inference=inference, inplace=inplace)[0]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("read", READS)
def test_a_fact_that_inference_gives_too_counts_once(read, kind, left_out):
    data = DATA + "\nex:p rdfs:range ex:Known ."
    shapes = (
        rule(kind)
        + """ex:S a sh:NodeShape ; sh:targetNode ex:a ; sh:sparql [ sh:select
        '''SELECT $this (COUNT(*) AS ?value) WHERE { $this <http://example.org/p> ?v .
          ?v a <http://example.org/Known> } GROUP BY $this''' ] ."""
    )
    [(_, count)] = same(shapes, data=data, read=read, inference="rdfs")[1]
    assert count.value == 6
    if read in (turbo, dataset):
        # Then the graph has it already. For other graphs, an older pyshacl-turbo hands over what
        # inference gives without the facts about literals, and the rule's facts are new.
        run(pyshacl_turbo, shapes, data=data, read=read, inference="rdfs", inplace=True)
        assert left_out() == []


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("read", READS)
def test_a_later_rule_uses_the_fact(read, kind):
    later = """ex:R2 a sh:NodeShape ; sh:order 2 ; sh:targetClass ex:Known ; sh:rule [
      a sh:TripleRule ; sh:subject ex:list ; sh:predicate ex:saw ; sh:object sh:this ] .
    ex:R0 a sh:NodeShape ; sh:order 0 ; sh:targetClass ex:Known ; sh:rule [
      a sh:TripleRule ; sh:subject ex:list ; sh:predicate ex:early ; sh:object sh:this ] ."""
    shapes = rule(kind) + later
    results = [
        set(run(package, shapes, read=way, function="shacl_rules").triples((EX.list, None, None)))
        for package, way in ((pyshacl, original), (pyshacl_turbo, read))
    ]
    # Differently written literals stay two.
    assert len(results[0]) == 6
    assert {tuple(t[:3]) for t in results[1]} == {tuple(t[:3]) for t in results[0]}


@pytest.mark.parametrize("first", KINDS)
@pytest.mark.parametrize("second", KINDS)
def test_a_fact_gives_another_fact_about_the_same_literal(first, second):
    chain = rule(second, 2, object=EX.Third).replace(
        "sh:targetObjectsOf ex:p", "sh:targetClass ex:Known"
    )
    last = SEES["target class"].replace("ex:Known", "ex:Third")
    assert len(same(rule(first) + chain + last)[1]) == 5


@pytest.mark.parametrize("iterate", [False, True])
def test_iterated_rules(iterate):
    # The second rule comes first, so it needs another pass.
    shapes = """ex:R a sh:NodeShape ; sh:targetObjectsOf ex:p ;
      sh:rule [ a sh:TripleRule ; sh:order 1 ; sh:subject sh:this ; sh:predicate rdf:type ;
        sh:object ex:Late ; sh:condition [ a sh:NodeShape ;
          sh:property [ sh:path rdf:type ; sh:hasValue ex:Known ] ] ] ;
      sh:rule [ a sh:TripleRule ; sh:order 2 ; sh:subject sh:this ; sh:predicate rdf:type ;
        sh:object ex:Known ] .""" + SEES["target class"].replace("ex:Known", "ex:Late")
    assert same(shapes, iterate_rules=iterate)[0] is not iterate


def test_a_condition_on_a_literal():
    shapes = (
        rule("triple", more="; sh:condition [ a sh:NodeShape ; sh:datatype xsd:integer ]")
        + SEES["target class"]
    )
    assert len(same(shapes)[1]) == 2


def test_a_constant_literal_as_subject():
    shapes = """ex:R a sh:NodeShape ; sh:targetNode ex:a ; sh:rule [ a sh:TripleRule ;
          sh:subject "k" ; sh:predicate rdf:type ; sh:object ex:Known ] .""" + SEES["target class"]
    assert same(shapes)[1] == [(Literal("k"), Literal("k"))]


def test_a_construct_with_a_variable_as_subject():
    shapes = """ex:R a sh:NodeShape ; sh:targetNode ex:a ; sh:rule [ a sh:SPARQLRule ; sh:construct
          "CONSTRUCT { ?v a <http://example.org/Known> } WHERE { $this ?p ?v }" ] .""" + SEES[
        "target class"
    ]
    assert len(same(shapes)[1]) == 5


@pytest.mark.parametrize("kind", KINDS)
def test_two_triples_per_literal(kind):
    shapes = rule(kind) + rule(kind, 2, predicate=EX.q, object=EX.o) + SEES["subjects"]
    same(shapes)


@pytest.fixture
def javascript(tmp_path):
    file = tmp_path / "rules.js"
    file.write_text("""
    var EX = "http://example.org/";
    var TYPE = TermFactory.namedNode("http://www.w3.org/1999/02/22-rdf-syntax-ns#type");
    function known($this) { return [[$this, TYPE, TermFactory.namedNode(EX + "Known")]]; }
    function looks($this) {
      var found = $data.find($this, TYPE, null).next();
      return found ? [[$this, TYPE, TermFactory.namedNode(EX + "Seen")]] : [];
    }""")

    def rules(order, name):
        return VALUES.format(
            order,
            f"""a sh:JSRule ; sh:jsFunctionName "{name}" ;
            sh:jsLibrary [ sh:jsLibraryURL "{file.as_uri()}"^^xsd:anyURI ]""",
        )

    return rules


@pytest.mark.skipif(not HAS_ENGINE, reason="pyduktape2 is not installed")
def test_a_rule_in_javascript(javascript, left_out):
    assert len(same(javascript(1, "known") + SEES["target class"], js=True)[1]) == 5
    assert left_out() == []


@pytest.mark.skipif(not HAS_ENGINE, reason="pyduktape2 is not installed")
def test_a_script_that_reads_the_data_misses_the_facts_with_a_warning(javascript, left_out):
    # A script gets its data as a graph of RDFLib, which cannot have these facts.
    run(pyshacl_turbo, javascript(1, "known") + javascript(2, "looks"), js=True)
    [warning] = left_out()
    assert "function" in warning
    assert "literal" in warning


@pytest.mark.skipif(not HAS_ENGINE, reason="pyduktape2 is not installed")
def test_a_script_in_rules_that_repeat_warns_once(javascript, left_out):
    # Each pass gives new facts about literals, and the script gets the data again.
    chain = "".join(
        rule("sparql", order, object=EX[f"C{order}"]).replace(
            "sh:targetObjectsOf ex:p", f"sh:targetClass ex:C{order + 1}"
        )
        for order in range(2, 8)
    )
    shapes = rule("triple", 1, object=EX.C8) + chain + javascript(9, "looks")
    for _ in range(2):
        run(pyshacl_turbo, shapes, js=True, iterate_rules=True)
        [warning] = left_out()
        assert "function" in warning


@pytest.mark.skipif(not HAS_ENGINE, reason="pyduktape2 is not installed")
def test_what_inference_says_about_literals_gives_no_warning(javascript, left_out):
    # Nearly every graph has such facts with inference, so a warning would say nothing.
    try:
        run(pyshacl_turbo, javascript(1, "looks"), js=True, inference="rdfs")
    except NotImplementedError:
        pytest.skip("this pyshacl-turbo has no inference beside JavaScript")
    assert [m for m in left_out() if "that rules gave" in m] == []


@pytest.mark.parametrize("read", READS)
@pytest.mark.parametrize("kind", KINDS)
def test_the_result_of_rules_leaves_the_fact_out(kind, read, left_out):
    result = run(pyshacl_turbo, rule(kind), read=read, function="shacl_rules")
    assert set(result.subjects(RDF.type, EX.Known)) == {EX.b}
    [warning] = left_out()
    assert "<http://example.org/R1>" in warning
    assert "5 facts" in warning
    assert "literal" in warning


@pytest.mark.parametrize("inference", [None, "rdfs"])
@pytest.mark.parametrize("read", [original, turbo, dataset])
def test_the_graph_of_the_caller_does_not_get_the_fact(read, inference, left_out):
    data = read(DATA)
    shapes = rule("triple") + rule("sparql", 2, object=EX.Second)
    options = {"shacl_graph": PREFIXES + shapes, "shacl_graph_format": "turtle"}
    pyshacl_turbo.validate(data, advanced=True, inplace=True, inference=inference, **options)
    assert set(data.subjects(RDF.type, EX.Known)) == {EX.b}
    assert set(data.subjects(RDF.type, EX.Second)) == {EX.b}
    warnings = [m for m in left_out() if "not in the result" in m]
    assert len(warnings) == 2


@pytest.mark.parametrize("command", ["validate", "rules"])
def test_the_command_line_warns_on_stderr(command, tmp_path):
    (tmp_path / "data.ttl").write_text(DATA)
    shapes = rule("sparql") + (SEES["target class"] if command == "validate" else "")
    (tmp_path / "shapes.ttl").write_text(PREFIXES + shapes)
    entry = "entrypoint" if command == "validate" else "rules_entrypoint"
    program = f"from pyshacl_turbo.cli import {entry}; {entry}()"
    arguments = ["-a", "-s"] if command == "validate" else ["-s"]
    result = subprocess.run(
        [sys.executable, "-c", program, *arguments, "shapes.ttl", "data.ttl"],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        check=False,
    )
    if command == "validate":
        assert result.returncode == 1
        assert "Results (5)" in result.stdout
    else:
        assert "5 facts" in result.stderr
        assert "5 facts" not in result.stdout


def test_a_failing_log_handler_changes_nothing():
    class Failing(logging.Handler):
        def emit(self, record):
            raise OSError("the log is full")

    logger, handler = logging.getLogger(LOGGER), Failing()
    logger.addHandler(handler)
    try:
        assert len(run(pyshacl_turbo, rule("triple"), function="shacl_rules"))
    finally:
        logger.removeHandler(handler)


def test_rules_without_literals_say_nothing(left_out):
    run(pyshacl_turbo, rule("triple"), data=PREFIXES + "ex:a ex:p ex:b .", function="shacl_rules")
    assert left_out() == []


def random_case(source):
    terms = ['"x"', '"x"@en', '"1"^^xsd:integer', '"01"^^xsd:integer', "5", "true", "ex:b", "ex:c"]
    data = PREFIXES + "".join(
        f"ex:{source.choice('abc')} ex:{source.choice('pq')} {source.choice(terms)} .\n"
        for _ in range(6)
    )
    kinds = ["Known", "Second", "Third"]
    shapes = ""
    for order in range(1, source.randint(2, 4)):
        kind = source.choice(kinds)
        target = source.choice(
            ["sh:targetObjectsOf ex:p", "sh:targetObjectsOf ex:q", f"sh:targetClass ex:{kind}"]
        )
        terms_of_rule = {"predicate": RDF.type, "object": EX[source.choice(kinds)]}
        if source.random() < 0.3:
            terms_of_rule["predicate"] = EX.q
        shapes += rule(source.choice(KINDS), order, **terms_of_rule).replace(
            "sh:targetObjectsOf ex:p", target
        )
    shape = source.choice([name for name in SEES if name != "node"])
    return data, shapes + SEES[shape].replace("ex:Known", f"ex:{source.choice(kinds)}")


@pytest.mark.parametrize("seed", range(60))
def test_random_rules_give_the_same_answer(seed):
    data, shapes = random_case(random.Random(seed))
    same(shapes, data=data, iterate_rules=seed % 3 == 0)
    named = {URIRef, rdflib.BNode}
    results = [
        {tuple(t[:3]) for t in run(package, shapes, data=data, function="shacl_rules")}
        for package in (pyshacl, pyshacl_turbo)
    ]
    assert {t for t in results[0] if type(t[0]) in named} == results[1]
