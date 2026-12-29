//! The same scope of variables with and without given variables: SPARQL 1.1, section 18.2.1.

use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, GraphName, Literal, NamedNode, Quad, Term, Variable};

/// `x p 1, 2, 3, 4 ; q 1, 2, 3`
fn data() -> Dataset {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    [("p", 4), ("q", 3)]
        .into_iter()
        .flat_map(|(predicate, last)| (1..=last).map(move |value| (predicate, value)))
        .map(|(predicate, value)| {
            let value = Literal::from(value);
            Quad::new(name("x"), name(predicate), value, GraphName::DefaultGraph)
        })
        .collect()
}

pub(crate) fn rows(evaluator: &QueryEvaluator, query: &str) -> Vec<String> {
    let query = spargebra::SparqlParser::new()
        .parse_query(&format!("{}", query))
        .unwrap();
    let data = data();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    let mut rows = rows
        .map(|row| {
            let mut row = row
                .unwrap()
                .iter()
                .map(|(name, term)| match term {
                    Term::Literal(value) => format!("{}={}", name.as_str(), value.value()),
                    term => format!("{}={term}", name.as_str()),
                })
                .collect::<Vec<_>>();
            row.sort_unstable();
            row.join(" ")
        })
        .collect::<Vec<_>>();
    rows.sort_unstable();
    rows
}

pub(crate) fn given(name: &str, value: i32) -> QueryEvaluator {
    let name = Variable::new_unchecked(name);
    QueryEvaluator::new().with_initial_bindings([(name, Term::from(Literal::from(value)))])
}

/// The evaluation for given variables, without any.
fn nothing_given() -> QueryEvaluator {
    QueryEvaluator::new().with_initial_bindings([])
}

/// Without given variables, and with one that the query does not mention.
fn check(query: &str, expected: &[&str]) {
    for (mode, evaluator) in [
        ("ordinary", QueryEvaluator::new()),
        ("nothing given", nothing_given()),
        ("other variable", given("other", 1)),
    ] {
        assert_eq!(rows(&evaluator, query), expected, "{mode}: {query}");
    }
}

#[test]
fn bind_in_a_group_does_not_see_the_outer_group() {
    for group in [
        "{ BIND(?v + 1 AS ?z) }",
        "{ { BIND(?v + 1 AS ?z) } }",
        "OPTIONAL { BIND(?v + 1 AS ?z) }",
    ] {
        let query = format!("SELECT * {{ <urn:x> <urn:q> ?v . {group} }}");
        check(&query, &["v=1", "v=2", "v=3"]);
        assert_eq!(rows(&given("v", 2), &query), ["v=2 z=3"], "{group}");
    }
    check(
        "SELECT * { <urn:x> <urn:q> ?v . { <urn:x> <urn:p> ?v BIND(?v + 1 AS ?z) } }",
        &["v=1 z=2", "v=2 z=3", "v=3 z=4"],
    );
    check(
        "SELECT * { <urn:x> <urn:q> ?v BIND(?v + 1 AS ?z) }",
        &["v=1 z=2", "v=2 z=3", "v=3 z=4"],
    );
}

#[test]
fn bind_of_a_variable_of_the_outer_group_joins() {
    let query = "SELECT * { VALUES ?v { 1 2 } { BIND(2 AS ?v) } }";
    check(query, &["v=2"]);
    check(
        "SELECT * { VALUES ?v { 1 2 } { SELECT ?v { BIND(2 AS ?v) } } }",
        &["v=2"],
    );
    check(
        "SELECT * { VALUES ?v { 3 4 } { SELECT (COUNT(*) AS ?v) { <urn:x> <urn:p> ?w } } }",
        &["v=4"],
    );
}

#[test]
fn a_condition_of_optional_does_not_see_the_outer_group() {
    let query = "SELECT * { <urn:x> <urn:q> ?v FILTER(?v < 3) { <urn:x> <urn:q> ?w FILTER(?w < 2) \
                 OPTIONAL { <urn:x> <urn:p> ?u FILTER(?v = 1 && ?u = 4) } } }";
    check(query, &["v=1 w=1", "v=2 w=1"]);
    assert_eq!(rows(&given("v", 1), query), ["u=4 v=1 w=1"]);
    check(
        "SELECT * { <urn:x> <urn:q> ?v OPTIONAL { <urn:x> <urn:p> ?u FILTER(?v = 1 && ?u = 4) } }",
        &["u=4 v=1", "v=2", "v=3"],
    );
}

#[test]
fn a_subquery_hides_the_variables_that_it_does_not_return() {
    let query = "SELECT * { <urn:x> <urn:q> ?v { SELECT ?w { <urn:x> <urn:p> ?w . <urn:x> <urn:q> ?v \
                 FILTER(?w = ?v && ?v < 3) } } }";
    check(
        query,
        &[
            "v=1 w=1", "v=1 w=2", "v=2 w=1", "v=2 w=2", "v=3 w=1", "v=3 w=2",
        ],
    );
    assert_eq!(rows(&given("v", 2), query), ["v=2 w=2"]);
    let query = "SELECT * { <urn:x> <urn:q> ?v { SELECT (COUNT(?w) AS ?n) { <urn:x> <urn:p> ?w \
                 FILTER(?w > ?v) } } }";
    check(query, &["n=0 v=1", "n=0 v=2", "n=0 v=3"]);
    assert_eq!(rows(&given("v", 3), query), ["n=1 v=3"]);
}

#[test]
fn a_filter_sees_the_variables_of_its_group_only() {
    check(
        "SELECT * { <urn:x> <urn:q> ?v { VALUES ?v { 1 2 } FILTER(?v = 1) } }",
        &["v=1"],
    );
    let query = "SELECT * { <urn:x> <urn:q> ?v { <urn:x> <urn:p> ?w FILTER(?w = ?v) } }";
    check(query, &[]);
    assert_eq!(rows(&given("v", 2), query), ["v=2 w=2"]);
}

#[test]
fn minus_in_a_group_compares_the_variables_of_its_group() {
    // As in RDFLib, a given variable is one that both sides of MINUS have.
    let query = "SELECT * { <urn:x> <urn:q> ?v { <urn:x> <urn:p> ?w FILTER(?w = 1) \
                 MINUS { VALUES ?v { 1 2 3 } } } }";
    for evaluator in [QueryEvaluator::new(), nothing_given()] {
        assert_eq!(rows(&evaluator, query), ["v=1 w=1", "v=2 w=1", "v=3 w=1"]);
    }
    check(
        "SELECT * { <urn:x> <urn:q> ?v { <urn:x> <urn:p> ?v MINUS { VALUES ?v { 1 2 } } } }",
        &["v=3"],
    );
    // A subquery without ?v has no variable in common with the right side.
    let query = "SELECT * { { SELECT ?w { <urn:x> <urn:p> ?w } } MINUS { <urn:x> <urn:q> ?v } }";
    check(query, &["w=1", "w=2", "w=3", "w=4"]);
    assert_eq!(rows(&given("v", 2), query), ["w=1", "w=2", "w=3", "w=4"]);
}

#[test]
fn optional_keeps_a_row_without_a_match() {
    check(
        "SELECT * { VALUES ?v { 1 2 } OPTIONAL { { SELECT ?v { BIND(2 AS ?v) } } } }",
        &["v=1", "v=2"],
    );
    // The inner group has the rows u=1 to 4, of which only one agrees with ?u outside.
    check(
        "SELECT * { VALUES ?u { 4 9 } { <urn:x> <urn:q> ?w FILTER(?w = 1) \
         OPTIONAL { <urn:x> <urn:p> ?u } } }",
        &["u=4 w=1"],
    );
}

#[test]
fn bind_keeps_the_exact_term() {
    check(
        "SELECT * { VALUES ?v { 1 } { VALUES ?w { 01 } BIND(?w AS ?z) } }",
        &["v=1 w=01 z=01"],
    );
}

#[test]
fn a_variable_without_a_value_in_a_group_stays_without_one() {
    // Each group has ?v without a value, and 1 row or 4 rows for every ?v outside.
    let all = |row: &str| [1, 2, 3].map(|v| row.replace('#', &v.to_string()));
    for (group, row) in [
        (
            "SELECT ?v (COUNT(?v) AS ?n) { OPTIONAL { <urn:x> <urn:r> ?v } } GROUP BY ?v",
            "n=0 v=#",
        ),
        (
            "SELECT ?v (COUNT(*) AS ?n) { VALUES (?v ?w) { (UNDEF 1) (UNDEF 2) (9 3) } } GROUP BY ?v",
            "n=2 v=#",
        ),
        (
            "{ VALUES (?v ?w) { (UNDEF 1) } BIND(BOUND(?v) AS ?z) }",
            "v=# w=1 z=false",
        ),
        (
            "{ VALUES (?v ?w) { (UNDEF 1) } FILTER(!BOUND(?v)) }",
            "v=# w=1",
        ),
        (
            "{ VALUES ?w { 1 } OPTIONAL { <urn:x> <urn:r> ?v } BIND(?v + 1 AS ?z) }",
            "v=# w=1",
        ),
    ] {
        let expected = all(row);
        let expected = expected.iter().map(String::as_str).collect::<Vec<_>>();
        check(
            &format!("SELECT * {{ <urn:x> <urn:q> ?v {{ {group} }} }}"),
            &expected,
        );
        check(
            &format!("SELECT * {{ <urn:x> <urn:q> ?v OPTIONAL {{ {group} }} }}"),
            &expected,
        );
    }
}

#[test]
fn casts_write_the_canonical_text_and_other_functions_the_written_one() {
    let query = |expression: &str| {
        let query = format!(
            "PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> SELECT ({expression} AS ?v) {{}}"
        );
        rows(&QueryEvaluator::new(), &query).remove(0)
    };
    for (written, datatype, canonical) in [
        ("01", "integer", "1"),
        ("+7", "integer", "7"),
        ("01", "long", "1"),
        ("2.50", "decimal", "2.5"),
        ("1.0", "decimal", "1"),
        ("-0.0", "decimal", "0"),
        (
            "2020-01-01T00:00:00+00:00",
            "dateTime",
            "2020-01-01T00:00:00Z",
        ),
        (
            "2020-01-01T00:00:00.50+02:00",
            "dateTime",
            "2020-01-01T00:00:00.5+02:00",
        ),
        ("2020-01-01T10:00:00", "dateTime", "2020-01-01T10:00:00"),
        ("2020-01-01+00:00", "date", "2020-01-01Z"),
        ("10:00:00-05:00", "time", "10:00:00-05:00"),
        ("1", "boolean", "true"),
    ] {
        let literal = format!("\"{written}\"^^xsd:{datatype}");
        assert_eq!(
            query(&format!("xsd:string({literal})")),
            format!("v={canonical}")
        );
        if cfg!(feature = "exact-term-builtins") {
            assert_eq!(query(&format!("STR({literal})")), format!("v={written}"));
            assert_eq!(
                query(&format!("CONCAT(STR({literal}), \"!\")")),
                format!("v={written}!")
            );
        }
    }
}

#[test]
fn a_subquery_in_optional_is_compared_with_the_left_row() {
    check(
        "SELECT * { <urn:x> <urn:q> ?v OPTIONAL { \
         { SELECT (COUNT(*) AS ?n) { <urn:x> <urn:p> ?w } } FILTER(?v > 1) } }",
        &["n=4 v=2", "n=4 v=3", "v=1"],
    );
    check(
        "SELECT * { <urn:x> <urn:q> ?v OPTIONAL { { SELECT ?z { VALUES ?w { 1 } } } <urn:x> <urn:p> ?v } }",
        &["v=1", "v=2", "v=3"],
    );
    check(
        "SELECT * { <urn:x> <urn:q> ?v { { SELECT ?z { VALUES ?w { 1 } } } <urn:x> <urn:p> ?v } }",
        &["v=1", "v=2", "v=3"],
    );
}

#[test]
fn a_filter_in_a_group_inside_exists_sees_the_outer_row() {
    for group in [
        "{ FILTER(?v > 1) }",
        "{ <urn:x> <urn:p> 9 } UNION { FILTER(?v > 1) }",
        "<urn:x> <urn:p> ?w { <urn:x> <urn:p> ?u FILTER(?v > 1) }",
    ] {
        check(
            &format!("SELECT * {{ <urn:x> <urn:q> ?v FILTER EXISTS {{ {group} }} }}"),
            &["v=2", "v=3"],
        );
    }
    // ?w is not of the outer row, but of the group around.
    check(
        "SELECT * { <urn:x> <urn:q> ?v FILTER EXISTS { \
         <urn:x> <urn:p> ?w { <urn:x> <urn:p> ?u FILTER(?u = ?w) } } }",
        &[],
    );
}

#[test]
fn a_join_keeps_duplicates() {
    check(
        "SELECT * { VALUES ?v { 1 } { SELECT ?w { VALUES ?w { 5 5 } } LIMIT 2 } }",
        &["v=1 w=5", "v=1 w=5"],
    );
}

/// As in RDFLib: triple patterns in the subquery see the outer row. Its conditions don't see
/// an outer variable that it does not return, but they do see a given one.
#[test]
fn a_subquery_inside_exists_hides_the_outer_row_from_its_conditions() {
    // `?v` is 1, 2 or 3 in the outer row; the given value is 3.
    for (group, expected, given_expected) in [
        (
            "SELECT ?z { <urn:x> <urn:p> ?z . ?s <urn:q> ?v }",
            "123",
            "3",
        ),
        ("SELECT ?z { ?z <urn:p>|<urn:none> ?v }", "123", "3"),
        ("SELECT ?z { <urn:x> <urn:none> ?v }", "", ""),
        ("SELECT ?z { FILTER(?v > 1) }", "", "3"),
        ("SELECT ?z { <urn:x> <urn:p> ?z FILTER(?z = ?v) }", "", "3"),
        (
            "SELECT ?z { <urn:x> <urn:p> ?z FILTER(?z = 4) }",
            "123",
            "3",
        ),
        (
            "SELECT (COUNT(*) AS ?n) { ?s <urn:p> ?v } HAVING(COUNT(*) = 1)",
            "123",
            "3",
        ),
        ("SELECT ?v { FILTER(?v > 1) }", "23", "3"),
        ("SELECT ?z { { SELECT ?z { FILTER(?v > 1) } } }", "", "3"),
    ] {
        let query = |not| {
            format!("SELECT ?v {{ <urn:x> <urn:q> ?v FILTER {not} EXISTS {{ {{ {group} }} }} }}")
        };
        let found = |evaluator: &QueryEvaluator, not| {
            rows(evaluator, &query(not)).concat().replace("v=", "")
        };
        for evaluator in [QueryEvaluator::new(), nothing_given(), given("other", 1)] {
            let others = "123".replace(|value| expected.contains(value), "");
            assert_eq!(found(&evaluator, ""), expected, "{group}");
            assert_eq!(found(&evaluator, "NOT"), others, "{group}");
        }
        let others = if given_expected.is_empty() { "3" } else { "" };
        assert_eq!(found(&given("v", 3), ""), given_expected, "{group}");
        assert_eq!(found(&given("v", 3), "NOT"), others, "{group}");
    }
}

/// As in RDFLib: the conditions of the right side of MINUS don't see the outer row, and a
/// variable that only they name is not shared with the left side.
#[test]
fn a_minus_inside_exists_hides_the_outer_row_from_its_conditions() {
    // `?v` is 1, 2 or 3 in the outer row.
    for (group, expected) in [
        (
            "?s <urn:p> ?z MINUS { ?s <urn:p> ?z FILTER(BOUND(?v)) }",
            "123",
        ),
        (
            "?s <urn:p> ?z MINUS { ?s <urn:p> ?z FILTER(!BOUND(?v)) }",
            "",
        ),
        (
            "?s <urn:p> ?z MINUS { ?t <urn:q> ?w FILTER(?v > 0) }",
            "123",
        ),
        (
            "?s <urn:q> ?v MINUS { ?t <urn:q> ?w FILTER(?v > 0) }",
            "123",
        ),
        (
            "?s <urn:p> ?z MINUS { { ?s <urn:p> ?z FILTER(?v > 0) } }",
            "123",
        ),
    ] {
        for (word, expected) in [
            ("EXISTS", expected.to_owned()),
            (
                "NOT EXISTS",
                "123".replace(|value| expected.contains(value), ""),
            ),
        ] {
            let query = format!("SELECT ?v {{ <urn:x> <urn:q> ?v FILTER {word} {{ {group} }} }}");
            for evaluator in [nothing_given(), given("other", 1)] {
                let found = rows(&evaluator, &query).concat().replace("v=", "");
                assert_eq!(found, expected, "{query}");
            }
        }
    }
}

#[test]
fn groups_inside_exists_see_the_outer_row() {
    check(
        "SELECT ?v { <urn:x> <urn:q> ?v FILTER EXISTS { BIND(?v + 1 AS ?z) <urn:x> <urn:q> ?z } }",
        &["v=1", "v=2"],
    );
    check(
        "SELECT ?v { <urn:x> <urn:q> ?v FILTER EXISTS { <urn:x> <urn:p> ?w \
         OPTIONAL { <urn:x> <urn:q> ?u FILTER(?v = 1) } FILTER(BOUND(?u)) } }",
        &["v=1"],
    );
}

#[test]
fn a_labelled_blank_node_is_new_for_each_row() {
    let query = "SELECT (BNODE(\"a\") AS ?x) (BNODE(\"a\") AS ?y) (BNODE(\"b\") AS ?z) \
                 { <urn:x> <urn:q> ?v }";
    for evaluator in [QueryEvaluator::new(), given("other", 1)] {
        let mut nodes = std::collections::HashSet::new();
        for row in rows(&evaluator, query) {
            let [x, y, z] = row.split(' ').collect::<Vec<_>>()[..] else {
                panic!("three nodes: {row}")
            };
            assert_eq!(x[2..], y[2..]);
            nodes.insert(x[2..].to_owned());
            nodes.insert(z[2..].to_owned());
        }
        assert_eq!(nodes.len(), 6);
    }
}

#[test]
fn a_cast_to_string_writes_the_value() {
    for (value, expected) in [
        ("1E0", "1"),
        ("1.0", "1"),
        ("2.50", "2.5"),
        ("007", "7"),
        ("\"0\"^^xsd:boolean", "false"),
        ("\"1e7\"^^xsd:double", "1.0E7"),
        ("\"-1.5e-7\"^^xsd:float", "-1.5E-7"),
        ("\"-0.0\"^^xsd:double", "-0"),
        ("\"INF\"^^xsd:float", "INF"),
        ("\"a\"@en", "a"),
        ("<urn:a>", "urn:a"),
        ("\"x\"^^xsd:integer", "x"),
        ("\"01\"^^<urn:type>", "01"),
    ] {
        let query = format!(
            "PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> SELECT (xsd:string({value}) AS ?v) {{}}"
        );
        check(&query, &[&format!("v={expected}")]);
        // STR gives the text as it was written, where the evaluator keeps it.
        if cfg!(not(feature = "exact-term-builtins")) {
            continue;
        }
        let query = query.replace("xsd:string(", "STR(");
        let written = value.split_once("^^").map_or(value, |(text, _)| text);
        let written = written
            .trim_end_matches("@en")
            .trim_matches(['"', '<', '>']);
        check(&query, &[&format!("v={written}")]);
    }
}

#[test]
fn aggregates_see_a_given_value_that_a_subquery_leaves_out() {
    let subquery = "{ SELECT ?n { BIND(5 AS ?n) } }";
    for (query, expected) in [
        (
            format!("SELECT (COUNT(?v) AS ?c) {{ {subquery} }}"),
            ["c=1"],
        ),
        (
            format!("SELECT (SUM(?v + ?n) AS ?c) {{ {subquery} }}"),
            ["c=7"],
        ),
        (
            format!("SELECT ?v (COUNT(*) AS ?c) {{ {subquery} }} GROUP BY ?v"),
            ["c=1 v=2"],
        ),
    ] {
        assert_eq!(rows(&given("v", 2), &query), expected, "{query}");
    }
    let nothing = format!("SELECT (COUNT(?v) AS ?c) {{ {subquery} }}");
    check(&nothing, &["c=0"]);
}
