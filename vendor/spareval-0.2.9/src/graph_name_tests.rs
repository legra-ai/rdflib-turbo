//! `BIND` in the braces of `GRAPH ?g`, where `?g` has no value yet (SPARQL 1.1, 18.5 and 18.6).

use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, NamedNode, Quad, Term, Variable};

fn name(name: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("urn:{name}"))
}

/// Two graphs with one triple each: `:a :p :b` in g and `:c :p :h` in h.
fn data() -> Dataset {
    [("a", "b", "g"), ("c", "h", "h")]
        .map(|(subject, object, graph)| {
            Quad::new(name(subject), name("p"), name(object), name(graph))
        })
        .into_iter()
        .collect()
}

/// The rows as `s z`, with `-` for a variable without a value.
fn rows(evaluator: &QueryEvaluator, pattern: &str, given: Option<(&str, &str)>) -> Vec<String> {
    let query = spargebra::SparqlParser::new()
        .parse_query(&format!("PREFIX : <urn:> SELECT ?g ?s ?z {{ {pattern} }}"))
        .unwrap_or_else(|error| panic!("{error}: {pattern}"));
    let mut prepared = evaluator.prepare(&query);
    if let Some((variable, value)) = given {
        prepared = prepared.substitute_variable(Variable::new_unchecked(variable), name(value));
    }
    let data = data();
    let QueryResults::Solutions(rows) = prepared.execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    let mut rows = rows
        .map(|row| {
            let row = row.unwrap();
            ["s", "z"]
                .map(|name| {
                    row.get(name).map_or_else(
                        || "-".to_owned(),
                        |term| term.to_string().replace("<urn:", "").replace('>', ""),
                    )
                })
                .join(" ")
        })
        .collect::<Vec<_>>();
    rows.sort();
    rows
}

fn every_route() -> [(&'static str, QueryEvaluator); 3] {
    [
        ("plan", QueryEvaluator::new()),
        ("alone", QueryEvaluator::new().without_optimizations()),
        (
            "RDFLib's order",
            QueryEvaluator::new().with_initial_bindings([]),
        ),
    ]
}

#[test]
fn bind_does_not_see_the_graph_around_it() {
    let nothing = ["a -", "c -"];
    let mut wrong = Vec::new();
    for (pattern, expected) in [
        ("GRAPH ?g { ?s :p ?o BIND(?g AS ?z) }", &nothing[..]),
        ("GRAPH ?g { BIND(?g AS ?z) ?s :p ?o }", &nothing),
        ("GRAPH ?g { ?s :p ?o { BIND(?g AS ?z) } }", &nothing),
        ("GRAPH ?g { ?s :p ?o { { BIND(?g AS ?z) } } }", &nothing),
        (
            "GRAPH ?g { ?s :p ?o { BIND(?g AS ?z) } UNION { ?s :q ?z } }",
            &nothing,
        ),
        (
            "GRAPH ?g { ?s :p ?o OPTIONAL { BIND(?g AS ?z) } }",
            &nothing,
        ),
        (
            "GRAPH ?g { ?s :p ?o { SELECT ?g ?z { BIND(?g AS ?z) } } }",
            &nothing,
        ),
        ("GRAPH ?g { SELECT ?s (?g AS ?z) { ?s :p ?o } }", &nothing),
        (
            "GRAPH ?g { SELECT ?g ?s (?g AS ?z) { ?s :p ?o } }",
            &nothing,
        ),
        ("GRAPH ?g { ?s :p ?o BIND(STR(?g) AS ?z) }", &nothing),
        (
            "GRAPH ?g { ?s :p ?o BIND(COALESCE(?g, :no) AS ?z) }",
            &["a no", "c no"],
        ),
        (
            "GRAPH ?g { ?s :p ?o BIND(IF(BOUND(?g), :yes, :no) AS ?z) }",
            &["a no", "c no"],
        ),
        // The value comes from outside, but not into the braces.
        (
            "BIND(:g AS ?g) GRAPH ?g { ?s :p ?o BIND(?g AS ?z) }",
            &["a -"],
        ),
        (
            "VALUES ?g { :g } GRAPH ?g { ?s :p ?o { BIND(?g AS ?z) } }",
            &["a -"],
        ),
        // So a value of ?g can't conflict with one that the BIND gives.
        ("GRAPH ?g { ?s :p ?z { BIND(?g AS ?z) } }", &["a b", "c h"]),
        (
            "GRAPH ?g { ?s :p ?z } MINUS { GRAPH ?g { ?s :p ?z { BIND(?g AS ?z) } } }",
            &[],
        ),
        (
            "GRAPH ?g { ?s :p ?z } OPTIONAL { GRAPH ?g { ?s :p ?z { BIND(?g AS ?z) } } BIND(1 AS ?hit) } FILTER(!BOUND(?hit))",
            &[],
        ),
        (
            "GRAPH ?g { ?s :p ?z } { SELECT (COUNT(*) AS ?n) { GRAPH ?g { ?s :p ?z { BIND(?g AS ?z) } } } } FILTER(?n = 0)",
            &[],
        ),
        // After the closing brace it has its value.
        ("GRAPH ?g { ?s :p ?o } BIND(?g AS ?z)", &["a g", "c h"]),
        (
            "GRAPH ?g { ?s :p ?o } { SELECT * { ?s ?p ?q } } BIND(?g AS ?z)",
            &[],
        ),
    ] {
        for (route, evaluator) in every_route() {
            let found = rows(&evaluator, pattern, None);
            if found != expected {
                wrong.push(format!("{route}: {pattern}\n  {found:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

#[test]
fn bind_sees_a_graph_name_that_its_group_binds() {
    let mut wrong = Vec::new();
    for (pattern, expected) in [
        ("GRAPH ?g { ?s :p ?g BIND(?g AS ?z) }", &["c h"][..]),
        (
            "GRAPH ?g { ?s :p ?g BIND(1 AS ?i) BIND(?g AS ?z) }",
            &["c h"],
        ),
        (
            "GRAPH ?g { ?s ?p ?o VALUES ?g { :g } BIND(?g AS ?z) }",
            &["a g"],
        ),
        (
            "GRAPH ?g { ?s :p ?o { SELECT ?g { ?x :p ?g } } BIND(?g AS ?z) }",
            &["c h"],
        ),
        (
            "GRAPH ?g { ?s :p* ?g BIND(?g AS ?z) FILTER(?s != ?g) }",
            &["c h"],
        ),
        (
            "GRAPH ?g { GRAPH ?g { ?s :p ?o } BIND(?g AS ?z) }",
            &["a g", "c h"],
        ),
    ] {
        for (route, evaluator) in every_route() {
            let found = rows(&evaluator, pattern, None);
            if found != expected {
                wrong.push(format!("{route}: {pattern}\n  {found:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

#[test]
fn bind_sees_a_given_graph_name() {
    let mut wrong = Vec::new();
    let given = [(Variable::new_unchecked("g"), Term::from(name("g")))];
    let initial = QueryEvaluator::new().with_initial_bindings(given);
    let (plan, alone) = (
        QueryEvaluator::new(),
        QueryEvaluator::new().without_optimizations(),
    );
    let substituted = Some(("g", "g"));
    for (pattern, expected) in [
        ("GRAPH ?g { ?s :p ?o BIND(?g AS ?z) }", "a g"),
        ("GRAPH ?g { ?s :p ?o { BIND(?g AS ?z) } }", "a g"),
        ("GRAPH ?g { ?s :p ?o OPTIONAL { BIND(?g AS ?z) } }", "a g"),
        (
            "GRAPH ?g { ?s :p ?o { SELECT ?g ?z { BIND(?g AS ?z) } } }",
            "a g",
        ),
        (
            "GRAPH ?g { ?s :p ?o BIND(IF(BOUND(?g), :yes, :no) AS ?z) }",
            "a yes",
        ),
        ("GRAPH ?g { ?s :p ?o } BIND(?g AS ?z)", "a g"),
        (
            "GRAPH ?g { ?s :p ?o { SELECT ?g ?z { BIND(IF(BOUND(?g), :yes, :no) AS ?z) VALUES ?g { :g } } } }",
            "a yes",
        ),
    ] {
        for (route, evaluator, value) in [
            ("initial value", &initial, None),
            ("plan", &plan, substituted),
            ("alone", &alone, substituted),
        ] {
            let found = rows(evaluator, pattern, value);
            if found != [expected] {
                wrong.push(format!("{route}: {pattern}\n  {found:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A substituted value counts only where every projection returns its variable.
#[test]
fn a_projection_hides_a_substituted_graph_name_from_bind() {
    let pattern = "{ SELECT ?s ?z { GRAPH ?g { ?s :p ?o BIND(?g AS ?z) } } }";
    for evaluator in [
        QueryEvaluator::new(),
        QueryEvaluator::new().without_optimizations(),
    ] {
        assert_eq!(rows(&evaluator, pattern, Some(("g", "g"))), ["a -", "c -"]);
    }
}

#[test]
fn conditions_and_exists_do_not_see_the_graph_around_them() {
    let both = ["a -", "c -"];
    let mut wrong = Vec::new();
    for (pattern, given, expected) in [
        ("GRAPH ?g { ?s :p ?o FILTER(?g = :g) }", None, &[][..]),
        ("GRAPH ?g { ?s :p ?o FILTER(BOUND(?g)) }", None, &[]),
        ("GRAPH ?g { ?s :p ?o FILTER(!BOUND(?g)) }", None, &both),
        (
            "GRAPH ?g { ?s :p ?o { FILTER(COALESCE(?g, :g) = :g) } }",
            None,
            &both,
        ),
        (
            "GRAPH ?g { ?s :p ?o OPTIONAL { ?s :p ?z FILTER(IF(BOUND(?g), false, true)) } }",
            None,
            &["a b", "c h"],
        ),
        ("GRAPH ?g { ?s :p ?g FILTER(?g = :h) }", None, &["c -"]),
        (
            "GRAPH ?g { ?s :p ?o FILTER EXISTS { ?s :p ?g } }",
            None,
            &both,
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER EXISTS { ?s :p ?u FILTER(?u = ?g) } }",
            None,
            &[],
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER NOT EXISTS { GRAPH ?g { :c :p ?u } } }",
            None,
            &[],
        ),
        // The patterns of EXISTS read the graph of their group.
        (
            "GRAPH ?g { ?s :p ?o FILTER NOT EXISTS { { SELECT ?u { :c :p ?u } } } }",
            None,
            &["a -"],
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER NOT EXISTS { :c :p ?u } }",
            None,
            &["a -"],
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER EXISTS { ?s :p ?u FILTER NOT EXISTS { :c :p ?u } } }",
            None,
            &["a -"],
        ),
        (
            "GRAPH ?g { ?s :p ?o } FILTER EXISTS { GRAPH ?g { ?s :p ?u FILTER(!BOUND(?g)) } }",
            None,
            &both,
        ),
        (
            "GRAPH ?g { SELECT ?g ?s (SAMPLE(?g) AS ?z) { ?s :p ?o } GROUP BY ?g ?s }",
            None,
            &both,
        ),
        ("GRAPH ?g { ?s :p ?o } FILTER(?g = :g)", None, &["a -"]),
        ("GRAPH ?g { ?s :p ?o FILTER(?g = :h) }", Some("h"), &["c -"]),
        (
            "GRAPH ?g { ?s :p ?o FILTER EXISTS { ?s :p ?g } }",
            Some("h"),
            &["c -"],
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER EXISTS { ?s :p ?g } }",
            Some("g"),
            &[],
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER EXISTS { ?s :p ?u FILTER(?u = ?g) } }",
            Some("h"),
            &["c -"],
        ),
    ] {
        let mut routes = every_route()
            .map(|(route, evaluator)| (route, evaluator, given.map(|value| ("g", value))));
        if let Some(value) = given {
            routes[2].1 = QueryEvaluator::new()
                .with_initial_bindings([(Variable::new_unchecked("g"), Term::from(name(value)))]);
            routes[2].2 = None;
        }
        for (route, evaluator, given) in routes {
            // EXISTS puts the value of ?g into its pattern, and SPARQL 1.1 (18.6) doesn't say what
            // BOUND(?g) is then. RDFLib's order has RDFLib's answer; the others may differ.
            if pattern.contains("EXISTS { GRAPH ?g { ?s :p ?u FILTER(!BOUND(?g))")
                && route != "RDFLib's order"
            {
                continue;
            }
            let answer = rows(&evaluator, pattern, given);
            if answer != expected {
                wrong.push(format!(
                    "{route}: {pattern} {given:?}: {answer:?}, not {expected:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// SPARQL 1.1 (18.6) compares ?g with the graph after the group, so a match of OPTIONAL with
/// another value drops the row, and no match keeps it.
#[test]
fn a_graph_name_in_optional_is_compared_after_the_group() {
    let data = [
        ("a", "p", "b", "g1"),
        ("a", "p", "b", "g2"),
        ("c", "p", "g2", "g2"),
        ("a", "p", "b", "g3"),
        ("g3", "l", "x", "g3"),
        ("a", "p", "b", "g4"),
        ("g4", "l", "x", "g4"),
        ("z", "l", "y", "g4"),
        ("a", "p", "b", "g5"),
        ("z", "l", "y", "g5"),
    ]
    .map(|(subject, predicate, object, graph)| {
        Quad::new(name(subject), name(predicate), name(object), name(graph))
    })
    .into_iter()
    .collect::<Dataset>();
    let mut wrong = Vec::new();
    for (optional, given, expected) in [
        ("?x :p ?g", None, "g2 c"),
        ("?g :l ?x", None, "g1 -|g2 -|g3 x|g4 x"),
        ("?g :l ?x FILTER(?x = :x)", None, "g1 -|g2 -|g3 x|g4 x|g5 -"),
        ("?g :l ?x FILTER(?g != :g3)", None, "g1 -|g2 -|g3 -|g4 x"),
        ("{ ?g :l ?x } UNION { ?x :p ?g }", None, "g2 c|g3 x|g4 x"),
        (
            "?s :zz ?y OPTIONAL { ?x :p ?g }",
            None,
            "g1 -|g2 -|g3 -|g4 -|g5 -",
        ),
        ("{ SELECT ?g ?x { ?g :l ?x } }", None, "g1 -|g2 -|g3 x|g4 x"),
        ("?g :l ?x", Some("g4"), "g4 x"),
        ("?g :l ?x", Some("g5"), "g5 -"),
        ("{ ?g :l ?x } UNION { ?x :q ?g }", Some("g5"), "g5 -"),
    ] {
        let query = format!(
            "PREFIX : <urn:> SELECT ?g ?x {{ GRAPH ?g {{ ?s :p :b OPTIONAL {{ {optional} }} }} }}"
        );
        let query = spargebra::SparqlParser::new().parse_query(&query).unwrap();
        for (route, mut evaluator) in every_route() {
            let mut value = given.map(name);
            if route == "RDFLib's order"
                && let Some(value) = value.take()
            {
                let given = [(Variable::new_unchecked("g"), Term::from(value))];
                evaluator = QueryEvaluator::new().with_initial_bindings(given);
            }
            let mut prepared = evaluator.prepare(&query);
            if let Some(value) = value {
                prepared = prepared.substitute_variable(Variable::new_unchecked("g"), value);
            }
            let QueryResults::Solutions(rows) = prepared.execute(&data).unwrap() else {
                panic!("expected SELECT solutions")
            };
            let mut rows = rows
                .map(|row| {
                    let row = row.unwrap();
                    let text = |name: &str| row.get(name).map_or("-".to_owned(), Term::to_string);
                    format!("{} {}", text("g"), text("x"))
                        .replace("<urn:", "")
                        .replace('>', "")
                })
                .collect::<Vec<_>>();
            rows.sort();
            if rows.join("|") != expected {
                wrong.push(format!(
                    "{route}: {optional} {given:?}: {rows:?}, not {expected}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// GRAPH joins ?g to the rows after the group (18.6), so MINUS in the group doesn't have it. The
/// rows are those of RDFLib 7.6.0 and an independent SPARQL engine, which agree on each of them.
#[test]
fn minus_does_not_have_the_name_of_the_graph_around_it() {
    let data = [
        ("a", "p", "b", "g1"),
        ("a", "p", "b", "g2"),
        ("c", "p", "g2", "g2"),
        ("a", "q", "g1", "g2"),
        ("a", "p", "b", "g3"),
        ("a", "q", "g3", "g3"),
        ("g3", "q", "a", "g3"),
        ("a", "q", "b", "g4"),
        ("b", "p", "c", "g4"),
    ]
    .map(|(subject, predicate, object, graph)| {
        Quad::new(name(subject), name(predicate), name(object), name(graph))
    })
    .into_iter()
    .collect::<Dataset>();
    let mut wrong = Vec::new();
    for (group, expected) in [
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?x :p ?g } }",
            "g1 a|g2 a|g2 c|g3 a|g4 b",
        ),
        ("GRAPH ?g { ?s :p ?o MINUS { ?s :q ?g } }", "g1 a|g2 c|g4 b"),
        ("GRAPH ?g { ?s :p ?o MINUS { ?s :q ?x } }", "g1 a|g2 c|g4 b"),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?u :q ?v } }",
            "g1 a|g2 a|g2 c|g3 a|g4 b",
        ),
        ("GRAPH ?g { ?s ?p ?g MINUS { ?s :q ?g } }", "g2 c"),
        ("GRAPH ?g { ?s ?p ?g MINUS { ?u :q ?g } }", "g2 c"),
        ("GRAPH ?g { ?s ?p ?g MINUS { ?u :q ?v } }", "g2 c|g3 a"),
        (
            "GRAPH ?g { ?s :p ?o MINUS { GRAPH ?g { ?s :q ?x } } }",
            "g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { GRAPH ?h { ?s :q ?x } } }",
            "g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { GRAPH ?h { ?s :q ?g } } }",
            "g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o } MINUS { GRAPH ?g { ?s :q ?x } }",
            "g1 a|g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o } MINUS { GRAPH ?h { ?s :q ?x } }",
            "g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?s :p ?x MINUS { ?s :q ?y } } }",
            "g2 a|g3 a",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?s :p ?x MINUS { ?u :q ?y } } }",
            "",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?s :p ?x MINUS { ?s :q ?g } } }",
            "g2 a|g3 a",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { { SELECT ?g { ?x :q ?g } } } }",
            "g1 a|g2 a|g2 c|g3 a|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { { SELECT ?g ?s { ?s :q ?g } } } }",
            "g1 a|g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { { SELECT ?s { ?s :q ?g } } } }",
            "g1 a|g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?s :p ?x OPTIONAL { ?s :q ?g } } }",
            "",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { { ?s :q ?x FILTER(?x != ?g) } UNION { ?u :p ?g } } }",
            "g1 a|g2 a|g2 c|g3 a|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?s :q ?x FILTER(?x = ?g) } }",
            "g1 a|g2 a|g2 c|g3 a|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { VALUES (?g ?s) { (:g1 :a) } } }",
            "g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o MINUS { ?s :q ?x } MINUS { ?x :p ?g } }",
            "g1 a|g2 c|g4 b",
        ),
        (
            "GRAPH ?g { ?s :p ?o FILTER NOT EXISTS { ?s :p ?x MINUS { ?s :q ?g } } }",
            "g2 a|g3 a",
        ),
    ] {
        let query = format!("PREFIX : <urn:> SELECT ?g ?s {{ {group} }}");
        let query = spargebra::SparqlParser::new().parse_query(&query).unwrap();
        for (route, evaluator) in every_route() {
            let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap()
            else {
                panic!("expected SELECT solutions")
            };
            let mut rows = rows
                .map(|row| {
                    let row = row.unwrap();
                    format!("{} {}", row["g"], row["s"])
                        .replace("<urn:", "")
                        .replace('>', "")
                })
                .collect::<Vec<_>>();
            rows.sort();
            if rows.join("|") != expected {
                wrong.push(format!("{route}: {group}: {rows:?}, not {expected}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Whatever is in its braces, `GRAPH ?g` reads one named graph after another, and joins `?g` with the
/// name of that graph at the end (18.6).
#[test]
fn every_group_in_graph_is_of_one_graph() {
    let data = data();
    let mut wrong = Vec::new();
    for (group, expected) in [
        // A subquery that doesn't return ?g reads the graph of its group.
        (
            "GRAPH ?g { ?s :p ?o } GRAPH ?g { SELECT ?z { ?z :p :b } }",
            "g a a",
        ),
        ("GRAPH ?g { ?s :p ?o { SELECT ?z { ?z :p :b } } }", "g a a"),
        (
            "GRAPH ?g { ?s :p ?o } GRAPH ?g { SELECT ?z { ?z :p ?g } }",
            "g a a|h c c",
        ),
        (
            "GRAPH ?g { ?s :p ?o } GRAPH ?g { SELECT ?z { ?x :p ?z } GROUP BY ?z }",
            "g a b|h c h",
        ),
        (
            "GRAPH ?g { ?s :p ?o } GRAPH ?g { SELECT DISTINCT ?z { { SELECT ?z { ?x :p ?z } } } }",
            "g a b|h c h",
        ),
        (
            "GRAPH ?g { ?s :p ?o } MINUS { GRAPH ?g { SELECT ?z { } } }",
            "",
        ),
        // A group without a triple of its own has a row for every graph.
        ("GRAPH ?g { VALUES ?z { :one } }", "g - one|h - one"),
        (
            "GRAPH ?g { ?s :p ?o } MINUS { GRAPH ?g { VALUES ?z { :one } } }",
            "",
        ),
        ("GRAPH ?g { GRAPH :g { ?s :p ?o } }", "g a -|h a -"),
        (
            "GRAPH ?z { GRAPH ?g { ?s :p ?o } }",
            "g a g|g a h|h c g|h c h",
        ),
        ("GRAPH ?o { GRAPH ?g { ?s :p ?o } }", "h c -"),
        (
            "GRAPH ?g { VALUES ?s { :a } FILTER EXISTS { ?s :p ?o } }",
            "g a -",
        ),
        (
            "GRAPH ?g { VALUES ?s { :a } BIND(EXISTS { ?s :p ?o } AS ?z) }",
            "g a true|h a false",
        ),
        // Without a match, OPTIONAL keeps that row.
        (
            "GRAPH ?g { GRAPH :g { ?s :p ?o } OPTIONAL { :c :p ?g } }",
            "g a -|h a -",
        ),
        (
            "GRAPH ?g { GRAPH :g { ?s :p ?o } OPTIONAL { :a :p ?g } }",
            "h a -",
        ),
        (
            "GRAPH ?g { VALUES ?s { :a } OPTIONAL { GRAPH ?g { } } }",
            "g a -|h a -",
        ),
        // A value for ?g has to be the name of the graph.
        ("GRAPH ?g { ?s :p ?o BIND(:h AS ?g) }", "h c -"),
        ("GRAPH ?g { BIND(:h AS ?g) ?s :p ?o }", "h c -"),
        ("GRAPH ?g { BIND(:other AS ?g) }", ""),
        // A row in which the group gives ?g no value.
        (
            "GRAPH ?g { ?s :p ?o OPTIONAL { ?s :q ?g } FILTER(!BOUND(?g)) }",
            "g a -|h c -",
        ),
        (
            "GRAPH ?g { ?s :p ?o OPTIONAL { ?s :p ?g } FILTER(!BOUND(?g)) }",
            "",
        ),
        (
            "GRAPH ?g { { ?s :p ?o } UNION { ?s :p ?g } MINUS { GRAPH ?g { } } }",
            "g a -|h c -",
        ),
        (
            "GRAPH ?g { ?s :p ?o OPTIONAL { ?s :q ?g } BIND(COALESCE(?g, :no) AS ?z) }",
            "g a no|h c no",
        ),
        (
            "GRAPH ?g { { VALUES (?s ?g) { (:a UNDEF) (UNDEF :h) } } ?s :p ?o }",
            "g a -|h c -",
        ),
    ] {
        let query = format!("PREFIX : <urn:> SELECT ?g ?s ?z {{ {group} }}");
        let query = spargebra::SparqlParser::new().parse_query(&query).unwrap();
        for (route, evaluator) in every_route() {
            let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap()
            else {
                panic!("expected SELECT solutions")
            };
            let mut rows = rows
                .map(|row| {
                    let row = row.unwrap();
                    ["g", "s", "z"]
                        .map(|name| match row.get(name) {
                            Some(Term::NamedNode(name)) => name.as_str().replace("urn:", ""),
                            Some(Term::Literal(value)) => value.value().to_owned(),
                            _ => "-".to_owned(),
                        })
                        .join(" ")
                })
                .collect::<Vec<_>>();
            rows.sort();
            if rows.join("|") != expected {
                wrong.push(format!("{route}: {group}: {rows:?}, not {expected}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
