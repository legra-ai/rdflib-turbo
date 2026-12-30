use crate::algebra::{GraphPattern, JoinAlgorithm};
use spargebra::{Query, SparqlParser};

/// The unsafe variables of the lazy join of `outer` and the group `nested`, or `never` if it never
/// compares.
fn unsafe_variables(outer: &str, nested: &str) -> String {
    let query = format!("PREFIX : <urn:> SELECT * {{ {outer} {{ {nested} }} }}");
    let Query::Select { pattern, .. } = SparqlParser::new()
        .with_rdflib_query_context()
        .parse_query(&query)
        .unwrap()
    else {
        panic!("SELECT")
    };
    let GraphPattern::Project { inner, .. } = GraphPattern::from_rdflib_algebra(&pattern) else {
        panic!("projection")
    };
    let GraphPattern::Join {
        algorithm: JoinAlgorithm::RdfLibLazy(join),
        left,
        right,
    } = *inner
    else {
        panic!("no lazy join: {query}")
    };
    let Some(unsafe_variables) = join.unsafe_variables else {
        return "never".to_owned();
    };
    // A prepared plan knows less, so it never calls more variables safe.
    let JoinAlgorithm::RdfLibLazy(prepared) = JoinAlgorithm::prepared_rdflib_lazy(&left, &right)
    else {
        panic!("lazy join")
    };
    let prepared = prepared.unsafe_variables.unwrap();
    assert!(
        unsafe_variables.iter().all(|name| prepared.contains(name)),
        "{query}"
    );
    let names = unsafe_variables
        .iter()
        .map(|variable| variable.as_str())
        .collect::<Vec<_>>();
    names.join(" ")
}

#[test]
fn a_join_whose_variables_all_have_a_value_is_safe() {
    let outer = "?y :p ?x .";
    for nested in [
        "BIND(:b AS ?x)",
        "SELECT ?x { BIND(:b AS ?x) }",
        "?y :q ?w BIND(?y AS ?x)",
        "?y :q ?w BIND(?y AS ?v) FILTER(?v != ?w) BIND(:b AS ?x)",
        "VALUES ?y { :a :b } BIND(?y AS ?x)",
        "{ ?y :q ?w } UNION { ?y :r ?v } BIND(?y AS ?x)",
        "?y :q ?w OPTIONAL { ?w :r ?v FILTER(?w != ?y && ?v != :c) } BIND(?y AS ?x)",
        "GRAPH ?h { ?u :q ?w } BIND(?h AS ?x)",
        "?y :q ?w FILTER EXISTS { ?y :r ?only } BIND(:b AS ?x)",
        "SELECT ?x { ?own :q ?w BIND(?own AS ?x) }",
        "SELECT ?x (COUNT(?own) AS ?n) { ?own :q ?w BIND(?own AS ?x) } GROUP BY ?x HAVING(COUNT(?own) > 1)",
        "SELECT ?x { ?own :q ?x } ORDER BY ?own",
        "SELECT ?x (COUNT(*) AS ?n) { ?w :q ?x } GROUP BY ?x HAVING(COUNT(*) > 1)",
        "?y :q ?w FILTER(?y - 1 < 2 * ?w && ?y <= 3 && ?w >= 1 && !sameTerm(?y, ?w))",
        "?y :q ?w MINUS { ?w :r ?v } BIND(:b AS ?x)",
        "?y :q ?w MINUS { ?y :r ?v } BIND(?y AS ?x)",
    ] {
        assert_eq!(unsafe_variables(outer, nested), "", "{nested}");
    }
}

#[test]
fn a_variable_that_only_the_outer_row_is_sure_to_have_is_unsafe() {
    let outer = "GRAPH ?g { ?y :p ?x }";
    for (nested, expected) in [
        ("BIND(?y AS ?x)", "y"),
        ("BIND(COALESCE(?y, :zz) AS ?x)", "y"),
        ("BIND(IRI(STR(?target)) AS ?x)", "target"),
        ("SELECT ?x { BIND(?y AS ?x) }", "y"),
        ("BIND(:b AS ?x) FILTER(!BOUND(?y))", "y"),
        ("BIND(IF(1 IN (2, ?y), :a, :b) AS ?x)", "y"),
        ("BIND(-?y + 1 AS ?x)", "y"),
        ("OPTIONAL { ?y :q ?w } BIND(?y AS ?x)", "y"),
        ("OPTIONAL { ?w :q ?v FILTER(?v = ?y) } BIND(:b AS ?x)", "y"),
        ("{ ?y :q ?w } UNION { ?v :q ?w } BIND(?y AS ?x)", "y"),
        ("VALUES ?y { UNDEF :a } BIND(?y AS ?x)", "y"),
        ("BIND(STR(:a) AS ?v) BIND(?v AS ?x)", "v"),
        ("GRAPH ?g { ?u :q ?w BIND(?g AS ?x) }", "g"),
        // The subquery has its own ?y, but it sees the outer one.
        ("SELECT ?x { ?y :q ?w BIND(?y AS ?x) }", "y"),
        ("SELECT (COUNT(?y) AS ?x) { ?y :q ?w }", "y"),
        (
            "SELECT ?x { ?w :q ?x } GROUP BY ?x HAVING(SUM(?w) > 1)",
            "HAVING",
        ),
        ("SELECT ?x { ?w :q ?x } ORDER BY ?y", "y"),
        ("BIND(:b AS ?x) FILTER EXISTS { ?y :q ?z }", "y"),
        (
            "BIND(:b AS ?x) FILTER NOT EXISTS { ?z :q ?w FILTER(?w = ?y) }",
            "y",
        ),
        ("BIND(IF(EXISTS { ?y :q ?z }, :a, :b) AS ?x)", "y"),
        (
            "?w :q ?v MINUS { ?w :r ?u FILTER(?u = ?y) } BIND(:b AS ?x)",
            "y",
        ),
        // MINUS compares every variable that both sides have, so also an outer ?y.
        ("?w :q ?v MINUS { ?w :r ?y } BIND(:b AS ?x)", "y"),
        (
            "?w :q ?v OPTIONAL { ?y :r ?w } MINUS { ?y :r ?w } BIND(:b AS ?x)",
            "y",
        ),
        ("SERVICE ?y { ?w :q ?v } BIND(:b AS ?x)", "y"),
        ("SERVICE SILENT :s { ?w :q ?v } BIND(?w AS ?x)", "w"),
    ] {
        let found = unsafe_variables(outer, nested);
        if expected == "HAVING" {
            // The sum has a generated name. It can be an error, and then it has no value.
            assert!(!found.is_empty(), "{nested}");
        } else {
            assert_eq!(found, expected, "{nested}");
        }
    }
}

#[test]
fn a_minus_whose_sides_may_share_nothing_is_never_safe() {
    // Both sides see the outer row, so MINUS always finds a shared variable. SPARQL removes
    // nothing if there is none.
    for nested in [
        "?v :q ?w MINUS { ?z :r ?u } BIND(:b AS ?x)",
        "?v :q ?w MINUS { ?y :r ?u } BIND(:b AS ?x)",
        "?v :q ?w OPTIONAL { ?v :r ?z } MINUS { ?z :r ?u } BIND(:b AS ?x)",
        "?v :q ?w MINUS { VALUES (?v ?z) { (UNDEF :a) } } BIND(:b AS ?x)",
        "?v :q ?w OPTIONAL { ?v :r ?t MINUS { ?z :r ?u } } BIND(:b AS ?x)",
        "{ ?v :q ?w MINUS { ?z :r ?u } } UNION { ?v :r ?w } BIND(:b AS ?x)",
        "SELECT ?x { ?v :q ?w MINUS { ?z :r ?u } BIND(:b AS ?x) }",
        "?v :q ?w MINUS { ?v :r ?u } MINUS { ?z :r ?t } BIND(:b AS ?x)",
        "?v :q ?w MINUS { ?v :r ?u MINUS { ?z :r ?t } } BIND(:b AS ?x)",
    ] {
        assert_eq!(unsafe_variables("?y :p ?x .", nested), "never", "{nested}");
    }
}

#[test]
fn the_left_side_counts_too() {
    // Inside MINUS and OPTIONAL the left side also sees the values of the row before it.
    assert_eq!(
        unsafe_variables("{ BIND(?y AS ?x) }", "BIND(:b AS ?x)"),
        "y"
    );
}

#[test]
fn a_join_in_optional_knows_the_variables_of_its_expressions() {
    for (query, expected) in [
        ("?y :p ?x { BIND(?y AS ?g) }", ""),
        (
            "?a :p ?b OPTIONAL { ?y :p ?x { ?y :q ?z BIND(?y AS ?g) } }",
            "y",
        ),
        (
            "?a :p ?b OPTIONAL { ?y :p ?x { BIND(:b AS ?g) FILTER EXISTS { ?z :q ?y } } }",
            "y z",
        ),
        ("?a :p ?b OPTIONAL { ?y :p ?x { BIND(:b AS ?g) } }", ""),
        (
            "?a :p ?b OPTIONAL { ?c :p ?d MINUS { ?y :p ?x { BIND(?y AS ?g) } } }",
            "y",
        ),
    ] {
        let query = format!("PREFIX : <urn:> SELECT * {{ {query} }}");
        let Query::Select { pattern, .. } = SparqlParser::new()
            .with_rdflib_query_context()
            .parse_query(&query)
            .unwrap()
        else {
            panic!("SELECT")
        };
        let mut pattern = GraphPattern::from_rdflib_algebra(&pattern);
        let found = loop {
            pattern = match pattern {
                GraphPattern::Project { inner, .. } => *inner,
                GraphPattern::LeftJoin { right, .. } | GraphPattern::Minus { right, .. } => *right,
                GraphPattern::Join {
                    algorithm: JoinAlgorithm::RdfLibLazy(join),
                    ..
                } => break join.optional_variables,
                other => panic!("{other:?}"),
            };
        };
        let names = found.iter().map(|name| name.as_str()).collect::<Vec<_>>();
        assert_eq!(names.join(" "), expected, "{query}");
    }
}

#[test]
fn a_counted_group_with_a_minus_that_sees_the_outer_row_is_not_checked() {
    for (group, plain, counted) in [
        ("{ ?z :q ?w MINUS { ?x :q ?v } }", true, false),
        ("{ MINUS { ?y :q ?v } }", true, false),
        ("{ ?y :q ?w MINUS { ?y :q ?v } }", true, true),
        ("{ BIND(?y AS ?x) }", true, true),
        ("{ BIND(UUID() AS ?x) }", false, false),
    ] {
        for (query, expected) in [
            (format!("?y :p ?x {group}"), plain),
            (
                format!("{{ SELECT (COUNT(*) AS ?n) {{ ?y :p ?x {group} }} }}"),
                counted,
            ),
            (
                format!("{{ SELECT ?y (MAX(?x) AS ?n) {{ ?y :p ?x {group} }} GROUP BY ?y }}"),
                counted,
            ),
        ] {
            let query = format!("PREFIX : <urn:> SELECT * {{ {query} }}");
            let Query::Select { pattern, .. } = SparqlParser::new()
                .with_rdflib_query_context()
                .parse_query(&query)
                .unwrap()
            else {
                panic!("SELECT")
            };
            let mut pattern = GraphPattern::from_rdflib_algebra(&pattern);
            let given = loop {
                pattern = match pattern {
                    GraphPattern::Project { inner, .. }
                    | GraphPattern::Extend { inner, .. }
                    | GraphPattern::Group { inner, .. } => *inner,
                    GraphPattern::Join {
                        algorithm: JoinAlgorithm::RdfLibLazy(join),
                        ..
                    } => break join.given_variables,
                    other => panic!("{other:?}"),
                };
            };
            assert_eq!(given.is_some(), expected, "{query}");
        }
    }
}

#[test]
fn a_prepared_plan_can_hold_joins_and_limits_inside_the_group() {
    let plan = |query: &str| {
        let Query::Select { pattern, .. } = SparqlParser::new()
            .parse_query(&format!("PREFIX : <urn:> {query}"))
            .unwrap()
        else {
            panic!("SELECT")
        };
        GraphPattern::from(&pattern)
    };
    let left = plan("SELECT * { ?y :p ?x }");
    for (right, expected) in [
        (
            "SELECT * { { ?y :q ?w } { ?w :r ?v } BIND(?v AS ?x) }",
            vec![],
        ),
        ("SELECT DISTINCT * { ?y :q ?w BIND(?y AS ?x) }", vec![]),
        ("SELECT * { ?w :q ?v BIND(?y AS ?x) } LIMIT 1", vec!["y"]),
    ] {
        let JoinAlgorithm::RdfLibLazy(join) =
            JoinAlgorithm::prepared_rdflib_lazy(&left, &plan(right))
        else {
            panic!("lazy join")
        };
        let found = join.unsafe_variables.unwrap();
        let names = found.iter().map(|name| name.as_str()).collect::<Vec<_>>();
        assert_eq!(names, expected, "{right}");
    }
}
