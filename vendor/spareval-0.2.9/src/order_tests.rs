use crate::dataset::ExpressionTerm;
use crate::eval::{cmp_literals, cmp_literals_by_key};
use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, Literal, NamedNode, Term};
use std::cmp::Ordering;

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
    // A large number is no text, boolean or date, like any other number.
    for other in ["\"a\"", "true", "\"a\"@en", "<urn:a>"] {
        assert_eq!(truth(&format!("{BIG} = {other}")), Some(false), "{other}");
        assert_eq!(truth(&format!("{other} != {BIG}")), Some(true), "{other}");
        assert_eq!(truth(&format!("{BIG} NOT IN ({other})")), Some(true));
    }
    assert_eq!(truth(&format!("{BIG} = \"a\"^^<urn:type>")), None);
    for (expression, expected) in [
        ("ABS(-9223372036854775808)", "9223372036854775808"),
        ("CEIL(170141183460469231731.5)", "170141183460469231732"),
        ("FLOOR(-170141183460469231731.5)", "-170141183460469231732"),
        ("ROUND(170141183460469231731.5)", "170141183460469231732"),
        ("ROUND(-170141183460469231731.5)", "-170141183460469231731"),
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

#[test]
fn aggregates_leave_out_missing_values_but_no_errors() {
    for (call, values, expected) in [
        ("SUM(?x)", "1 UNDEF 3", Some("4")),
        ("SUM(DISTINCT ?x)", "1 UNDEF 1", Some("1")),
        ("SUM(?x + 1)", "1 UNDEF 3", Some("6")),
        ("SUM(?x)", "UNDEF", Some("0")),
        ("AVG(?x)", "1 UNDEF 3", Some("2")),
        ("MIN(?x)", "3 UNDEF 1", Some("1")),
        ("MAX(?x)", "UNDEF 1 3", Some("3")),
        ("MAX(?x)", "UNDEF", None),
        ("MIN(?x + 1)", "1 UNDEF", None),
        ("SUM(6 / ?x)", "1 0", None),
        ("SUM(6 / ?x)", "UNDEF 1 0", None),
        ("MIN(6 / ?x)", "1 0", None),
        // The W3C test agg-err-01.
        ("AVG(?x)", "1 \"a\" 3", None),
        ("AVG(?x)", "1 <urn:a> 3", None),
    ] {
        assert_eq!(
            rows(&format!(
                "SELECT ({call} AS ?v) {{ VALUES ?x {{ {values} }} }}"
            )),
            [expected.map(str::to_owned)],
            "{call} {values}"
        );
    }
}

#[test]
fn tagged_texts_are_conditions_and_terms_without_order_are_errors() {
    for (expression, expected) in [
        ("!\"a\"@en", Some(false)),
        ("!\"\"@en", Some(true)),
        ("<urn:a> IN ()", Some(false)),
        ("<urn:a> NOT IN ()", Some(true)),
        ("\"a\"^^<urn:t> IN ()", Some(false)),
        ("?missing IN ()", None),
        ("<urn:a> <= <urn:a>", None),
        ("\"a\"^^<urn:t> >= \"a\"^^<urn:t>", None),
        ("\"a\"^^xsd:token <= \"a\"^^xsd:token", None),
        ("\"a\"^^xsd:integer <= \"a\"^^xsd:integer", Some(true)),
        ("\"a\"^^<urn:t> = \"a\"^^<urn:t>", Some(true)),
        ("\"a\"@en <= \"a\"@en", Some(true)),
    ] {
        assert_eq!(truth(expression), expected, "{expression}");
    }
}

#[test]
fn a_substring_can_start_or_end_beyond_the_fixed_size_integers() {
    for (start, expected) in [
        ("99999999999999999999", ""),
        ("9223372036854775807, 9223372036854775807", ""),
        ("2, 99999999999999999999", "bc"),
        ("-99999999999999999999", "abc"),
    ] {
        assert_eq!(
            rows(&format!("SELECT (SUBSTR(\"abc\", {start}) AS ?v) {{}}")),
            [Some(expected.to_owned())],
            "{start}"
        );
    }
}

#[test]
fn constructors_accept_what_rdflib_accepts() {
    for (expression, expected) in [
        ("IRI(\"abc\")", Some("<abc>")),
        ("IRI(12)", Some("<12>")),
        ("IRI(\"a\"@en)", Some("<a>")),
        ("IRI(\"04:05:06\"^^xsd:time)", Some("<04:05:06>")),
        ("IRI(\"a b\")", None),
        ("IRI(BNODE())", None),
        ("isBLANK(BNODE(12))", Some("true")),
        ("BNODE(12) = BNODE(12)", Some("true")),
        ("BNODE(12) = BNODE(\"12\")", Some("false")),
        ("BNODE(\"a b\") = BNODE(\"a b\")", Some("true")),
        ("isBLANK(BNODE(\"\"))", Some("true")),
        ("BNODE(<urn:a>)", None),
        ("DATATYPE(STRDT(\"a\", \"urn:t\"))", Some("<urn:t>")),
        ("STRDT(<urn:a>, <urn:t>)", None),
        ("STRDT(12, <urn:t>)", None),
        ("STRDT(\"a\"@en, <urn:t>)", None),
        (
            "DATATYPE(STRDT(\"a\", \"\"))",
            Some("<http://www.w3.org/2001/XMLSchema#string>"),
        ),
        ("STRDT(\"a\", \"a b\")", None),
        ("LANG(STRLANG(\"a\", \"nl\"@en))", Some("nl")),
        ("STRLANG(\"a\", \"\")", None),
        ("STRLANG(\"a\", 12)", None),
        ("STRLANG(\"a\"@en, \"nl\")", None),
        ("MD5(\"a\"@en)", Some("0cc175b9c0f1b6a831c399e269772661")),
        ("MD5(1)", None),
        ("LANGMATCHES(\"en-US\"@en, \"EN\"@en)", Some("true")),
        ("LANGMATCHES(\"\"@en, \"*\")", Some("false")),
    ] {
        assert_eq!(
            rows(&format!("SELECT ({expression} AS ?v) {{}}")),
            [expected.map(str::to_owned)],
            "{expression}"
        );
    }
    assert_eq!(
        rows("BASE <http://b/d/e> SELECT (IRI(\"x\"@en) AS ?v) {}"),
        [Some("<http://b/d/x>".to_owned())]
    );
}

/// Literals of every type, with equal values, special values and invalid texts.
fn literals_of_every_type() -> Vec<(Literal, ExpressionTerm)> {
    let typed = [
        (
            "integer",
            "-7 0 7 007 9223372036854775807 9223372036854775808 -99999999999999999999 x",
        ),
        ("long", "-7 7 07 x"),
        (
            "unsignedLong",
            "7 18446744073709551615 18446744073709551616 -1",
        ),
        ("nonNegativeInteger", "0 99999999999999999999 -1"),
        (
            "decimal",
            "-7.5 7 7.0 7.5 0.0000000000000000001 99999999999999999999.5 x",
        ),
        ("float", "-INF -7.5 -0.0 0.0 0.1 7 7.5 INF NaN x"),
        ("double", "-INF -7.5 -0.0 0.0 0.1 7 7.5 1e300 INF NaN x"),
        ("boolean", "false 0 true 1 x"),
        ("string", "a b"),
        (
            "dateTime",
            "2020-01-01T00:00:00 2020-01-01T00:00:00Z 2020-01-01T02:00:00+02:00 \
             2019-12-31T23:59:59.5Z -0044-03-15T00:00:00Z x",
        ),
        (
            "date",
            "2020-01-01 2020-01-01Z 2020-01-01+02:00 2019-12-31Z x",
        ),
        ("time", "10:00:00 10:00:00Z 12:00:00+02:00 09:59:59.5 x"),
        ("gYear", "2020 2020Z 2019 x"),
        ("gYearMonth", "2020-01 2020-01Z x"),
        ("gMonth", "--01 --02Z x"),
        ("gMonthDay", "--01-01 --02-29Z x"),
        ("gDay", "---01 ---02Z x"),
        ("duration", "P1M P30D P1Y PT0S -P1D x"),
        ("yearMonthDuration", "P1M P1Y P12M x"),
        ("dayTimeDuration", "P1D PT24H PT0S x"),
        ("anyURI", "a b"),
    ];
    let typed = typed.into_iter().flat_map(|(name, values)| {
        let datatype = NamedNode::new_unchecked(format!("{XSD}{name}"));
        values
            .split_ascii_whitespace()
            .map(move |value| Literal::new_typed_literal(value, datatype.clone()))
    });
    let tagged = [
        ("a", "en"),
        ("a", "nl"),
        ("b", "en"),
        ("", "en"),
        ("a", "en-gb"),
    ]
    .map(|(value, language)| Literal::new_language_tagged_literal_unchecked(value, language));
    let plain = ["", "a", "a b", "\u{e9}", "\u{1f600}"].map(Literal::from);
    let mut literals = typed.chain(tagged).chain(plain).collect::<Vec<_>>();
    #[cfg(feature = "sparql-12")]
    for direction in [oxrdf::BaseDirection::Ltr, oxrdf::BaseDirection::Rtl] {
        literals.push(Literal::new_directional_language_tagged_literal_unchecked(
            "a", "en", direction,
        ));
    }
    literals.push(Literal::new_typed_literal(
        "a",
        NamedNode::new_unchecked("urn:type"),
    ));
    literals
        .into_iter()
        .map(|literal| (literal.clone(), Term::from(literal).into()))
        .collect()
}

#[test]
fn the_direct_comparison_of_two_literals_gives_the_general_order() {
    let literals = literals_of_every_type();
    let mut order_of_one_type = 0;
    for (left, a) in &literals {
        for (right, b) in &literals {
            let order = cmp_literals(a, b);
            assert_eq!(order, cmp_literals_by_key(a, b), "{left} and {right}");
            assert_eq!(order, cmp_literals(b, a).reverse(), "{left} and {right}");
            if order != Ordering::Equal && std::mem::discriminant(a) == std::mem::discriminant(b) {
                order_of_one_type += 1;
            }
        }
    }
    assert!(order_of_one_type > 100, "only {order_of_one_type} pairs");
}

/// Of two values at the same moment the one without a time zone is first, as in RDFLib.
#[test]
fn a_date_without_a_time_zone_comes_before_the_same_moment_with_one() {
    for (datatype, before, plain, zoned, after) in [
        (
            "dateTime",
            "2020-01-01T11:59:59Z",
            "2020-01-01T12:00:00",
            "2020-01-01T12:00:00Z",
            "2020-01-01T12:00:01",
        ),
        #[cfg(feature = "sep-0002")]
        (
            "date",
            "2020-01-01Z",
            "2020-01-02",
            "2020-01-02Z",
            "2020-01-03",
        ),
        #[cfg(feature = "sep-0002")]
        ("time", "11:59:59Z", "12:00:00", "12:00:00Z", "12:00:01"),
        #[cfg(feature = "calendar-ext")]
        ("gYear", "2019Z", "2020", "2020Z", "2021"),
        #[cfg(feature = "calendar-ext")]
        ("gYearMonth", "2020-01Z", "2020-02", "2020-02Z", "2020-03"),
        #[cfg(feature = "calendar-ext")]
        ("gMonth", "--01Z", "--02", "--02Z", "--03"),
        #[cfg(feature = "calendar-ext")]
        ("gMonthDay", "--01-01Z", "--01-02", "--01-02Z", "--01-03"),
        #[cfg(feature = "calendar-ext")]
        ("gDay", "---01Z", "---02", "---02Z", "---03"),
    ] {
        let sorted = [before, plain, zoned, after];
        for input in [sorted, [after, zoned, plain, before]] {
            let data = input
                .map(|value| format!("\"{value}\"^^xsd:{datatype}"))
                .join(" ");
            let found = rows(&format!(
                "SELECT ?v {{ VALUES ?v {{ {data} }} }} ORDER BY ?v"
            ));
            assert_eq!(found, sorted.map(|value| Some(value.to_owned())), "{data}");
            // The extremes of two values that differ only in the time zone.
            let [first, second] = if input == sorted {
                [plain, zoned]
            } else {
                [zoned, plain]
            };
            let pair = format!("\"{first}\"^^xsd:{datatype} \"{second}\"^^xsd:{datatype}");
            for (aggregate, expected) in [("MIN", plain), ("MAX", zoned)] {
                let found = rows(&format!(
                    "SELECT ({aggregate}(?x) AS ?v) {{ VALUES ?x {{ {pair} }} }}"
                ));
                assert_eq!(found, [Some(expected.to_owned())], "{aggregate} of {pair}");
            }
        }
    }
}
