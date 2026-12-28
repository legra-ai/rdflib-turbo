use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, Term};

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

fn rows(query: &str) -> Vec<Option<String>> {
    let query = spargebra::SparqlParser::new()
        .parse_query(&format!("PREFIX xsd: <{XSD}> {query}"))
        .unwrap();
    let data = Dataset::new();
    let evaluator = QueryEvaluator::new();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    rows.map(|row| {
        row.unwrap().get("v").map(|term| match term {
            Term::Literal(literal) => literal.value().to_owned(),
            term => term.to_string(),
        })
    })
    .collect()
}

/// The value of an expression, or None for an expression error.
fn truth(expression: &str) -> Option<bool> {
    let value = rows(&format!("SELECT ({expression} AS ?v) {{}}")).remove(0)?;
    Some(value.parse().unwrap())
}

fn check(left: &str, right: &str, expected: [Option<bool>; 4]) {
    for (operator, expected) in ["<", "<=", ">", ">="].into_iter().zip(expected) {
        let expression = format!("{left} {operator} {right}");
        assert_eq!(truth(&expression), expected, "{expression}");
    }
}

#[test]
fn booleans_are_ordered_false_before_true() {
    const LESS: [Option<bool>; 4] = [Some(true), Some(true), Some(false), Some(false)];
    const EQUAL: [Option<bool>; 4] = [Some(false), Some(true), Some(false), Some(true)];
    const GREATER: [Option<bool>; 4] = [Some(false), Some(false), Some(true), Some(true)];
    check("false", "true", LESS);
    check("true", "false", GREATER);
    check("true", "true", EQUAL);
    check("false", "\"0\"^^xsd:boolean", EQUAL);
    check("\"0\"^^xsd:boolean", "\"1\"^^xsd:boolean", LESS);
    // The operator table has no comparison of a boolean with another type.
    check("false", "1", [None; 4]);
    check("false", "\"true\"", [None; 4]);
}

#[test]
fn comparisons_with_nan_are_false_and_not_errors() {
    const NAN: &str = "\"NaN\"^^xsd:double";
    for other in [
        "1",
        "1.5",
        "1e0",
        "\"INF\"^^xsd:float",
        NAN,
        "\"NaN\"^^xsd:float",
    ] {
        check(NAN, other, [Some(false); 4]);
        check(other, NAN, [Some(false); 4]);
    }
    check(NAN, "\"a\"", [None; 4]);
}

#[test]
fn ordering_and_extremes_put_booleans_before_numbers_and_strings() {
    for values in [
        "\"b\" 10 true 9 false \"5\" 1.5",
        "1.5 \"5\" false 9 true 10 \"b\"",
    ] {
        let sorted = |modifier: &str| {
            rows(&format!(
                "SELECT ?v {{ VALUES ?v {{ {values} }} }} ORDER BY {modifier}"
            ))
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
        };
        let mut expected = ["false", "true", "1.5", "9", "10", "5", "b"];
        assert_eq!(sorted("?v"), expected);
        expected.reverse();
        assert_eq!(sorted("DESC(?v)"), expected);
        for (function, expected) in [("MIN", "false"), ("MAX", "b")] {
            assert_eq!(
                rows(&format!(
                    "SELECT ({function}(?x) AS ?v) {{ VALUES ?x {{ {values} }} }}"
                )),
                [Some(expected.to_owned())]
            );
        }
    }
}

/// `sort_unstable_by` panics when it finds that the comparison isn't an order.
#[test]
fn ordering_of_mixed_types_is_a_total_order() {
    let mut values = Vec::new();
    for value in 1..40 {
        values.extend([
            value.to_string(),
            format!("\"{value}\""),
            format!("\"{value}\"@en"),
            format!("\"{value}\"^^xsd:float"),
            format!("\"20{value:02}-01-01T00:00:00\"^^xsd:dateTime"),
            format!("\"20{value:02}-01-01T01:00:00Z\"^^xsd:dateTime"),
            format!("\"20{value:02}-01-01\"^^xsd:date"),
            format!("\"P{value}M\"^^xsd:duration"),
            format!("\"P{}D\"^^xsd:duration", value * 30),
        ]);
    }
    values.extend(["true", "false", "\"NaN\"^^xsd:double", "<urn:x>"].map(str::to_owned));
    let mut state = 1_u64;
    let mut expected = None;
    for _ in 0..20 {
        for index in (1..values.len()).rev() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let other = usize::try_from(state >> 33).unwrap() % (index + 1);
            values.swap(index, other);
        }
        let sorted = rows(&format!(
            "SELECT ?v {{ VALUES ?v {{ {} }} }} ORDER BY ?v DATATYPE(?v) STR(?v)",
            values.join(" ")
        ));
        assert_eq!(sorted.len(), values.len());
        assert_eq!(expected.get_or_insert_with(|| sorted.clone()), &sorted);
    }
}

#[test]
fn numbers_beyond_the_fixed_size_types_compare_and_calculate_by_value() {
    const BIG: &str = "99999999999999999999";
    const LESS: [Option<bool>; 4] = [Some(true), Some(true), Some(false), Some(false)];
    check("1.5e0", BIG, LESS);
    check(&format!("-{BIG}"), "-5", LESS);
    check(BIG, &format!("{BIG}.5"), LESS);
    check(BIG, "\"NaN\"^^xsd:double", [Some(false); 4]);
    assert_eq!(
        truth(&format!("{BIG} = \"0{BIG}\"^^xsd:integer")),
        Some(true)
    );
    for (expression, expected) in [
        ("9223372036854775807 + 1", "9223372036854775808"),
        ("-9223372036854775807 - 2", "-9223372036854775809"),
        ("99999999999999999999 - 99999999999999999998", "1"),
        ("99999999999999999999 / 2", "49999999999999999999.5"),
    ] {
        assert_eq!(
            rows(&format!("SELECT ({expression} AS ?v) {{}}")),
            [Some(expected.to_owned())]
        );
    }
    assert_eq!(
        rows(&format!(
            "SELECT ?v {{ VALUES ?v {{ {BIG} -5 1e30 -{BIG} 0.5 }} }} ORDER BY ?v"
        )),
        [&format!("-{BIG}"), "-5", "0.5", BIG, "1e30"].map(|value| Some(value.to_owned()))
    );
}

#[test]
fn extremes_and_samples_keep_the_term() {
    for function in ["MIN", "MAX", "SAMPLE"] {
        assert_eq!(
            rows(&format!(
                "SELECT (STR(?m) AS ?v) {{ {{ SELECT ({function}(?x) AS ?m) {{ VALUES ?x {{ \"01\"^^xsd:long }} }} }} }}"
            )),
            [Some(
                if cfg!(feature = "exact-term-builtins") {
                    "01"
                } else {
                    "1"
                }
                .to_owned()
            )]
        );
    }
}

#[test]
fn group_concat_joins_the_text_of_every_value() {
    let concat = |argument: &str, values: &str| {
        rows(&format!(
            "SELECT (GROUP_CONCAT({argument}) AS ?v) {{ VALUES ?x {{ {values} }} }}"
        ))
    };
    for (argument, values, expected) in [
        ("?x", "\"a\" 1 true", "a 1 true"),
        ("?x", "<urn:a> \"b\"", "urn:a b"),
        ("?x", "\"a\"@en \"b\"@en", "a b"),
        ("?x", "UNDEF 1 UNDEF", "1"),
        ("?x", "UNDEF", ""),
        ("STR(?x)", "1 UNDEF 2", "1 2"),
        ("?x + 1", "UNDEF 2", "3"),
        ("DISTINCT ?x", "1 1 \"1\" 2", "1 1 2"),
        ("?x; SEPARATOR=\"\"", "\"\" 1 2", "12"),
    ] {
        assert_eq!(
            concat(argument, values),
            [Some(expected.to_owned())],
            "{argument} {values}"
        );
    }
    // Unlike a missing value, an expression error makes the result an error.
    assert_eq!(concat("1 / ?x", "1 0"), [None]);
    assert_eq!(concat("1 / ?x", "0 UNDEF 1"), [None]);
    if cfg!(feature = "exact-term-builtins") {
        assert_eq!(
            concat("?x", "\"01\"^^xsd:integer 1.50"),
            [Some("01 1.50".to_owned())]
        );
    }
}
