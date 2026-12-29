//! An aggregate gives the very term that BIND gives for the same expression.
use crate::expression::can_return_exact_term;
use crate::{QueryEvaluator, QueryResults};
use oxrdf::{Dataset, Literal, NamedNode, Term};
use spargebra::SparqlParser;
use spargebra::algebra::Expression as Parsed;
use spargebra::algebra::GraphPattern;
use sparopt::algebra::Expression;

const PREFIXES: &str = "PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> ";
const KEEP: &str = "urn:keep";

/// Values whose text or datatype gets lost in a calculation.
const VALUES: &[&str] = &[
    "\"01\"^^xsd:integer",
    "\"1\"^^xsd:long",
    "\"+9223372036854775808\"^^xsd:integer",
    "\"1.50\"^^xsd:decimal",
    "\"1.50e0\"^^xsd:double",
    "\"-0.0\"^^xsd:float",
    "\"NaN\"^^xsd:double",
    "\"1\"^^xsd:boolean",
    "\"2020-01-01T00:00:00.0Z\"^^xsd:dateTime",
    "\"2020-01-01T01:00:00+01:00\"^^xsd:dateTime",
    "\"2020-01-01+00:00\"^^xsd:date",
    "\"24:00:00\"^^xsd:time",
    "\"PT24H\"^^xsd:dayTimeDuration",
    "\"P12M\"^^xsd:yearMonthDuration",
    "\"text\"",
    "\"text\"@en",
    "\"text\"^^<urn:own>",
    "<http://a/b>",
];

/// Expressions whose value says everything.
const CALCULATED: &[&str] = &[
    "<urn:a>",
    "0",
    "\"\"",
    "\"text\"@en",
    "\"text\"@en-US",
    "\"text\"^^<urn:own>",
    "\"text\"^^xsd:integer",
    "\"NaN\"^^xsd:double",
    "true",
    "1.5",
    "\"2020-01-01T00:00:00Z\"^^xsd:dateTime",
    "\"2020-01-01T00:00:00\"^^xsd:dateTime",
    "COALESCE(?x + 1, 0)",
    "COALESCE(STR(?x), \"\")",
    "IF(isIRI(?x), <urn:a>, ?x + 1)",
    "?x = 1 || ?x = 2",
    "?x = 1 && ?x = 2",
    "?x = 1",
    "?x != 1",
    "sameTerm(?x, 1)",
    "?x > 1",
    "?x >= 1",
    "?x < 1",
    "?x <= 1",
    "?x IN (1, 2)",
    "?x + 1",
    "?x + \"P1D\"^^xsd:dayTimeDuration",
    "?x - 1",
    "?x * 2",
    "?x / 2",
    "+?x",
    "-?x",
    "!?x",
    "EXISTS { FILTER(?x = 1) }",
    "BOUND(?x)",
    "IF(?x = 1, ?x + 1, STR(?x))",
    "COALESCE(?x + 1, STR(?x))",
    "STR(?x)",
    "LANG(?x)",
    "LANGMATCHES(LANG(?x), \"en\")",
    "DATATYPE(?x)",
    "IRI(CONCAT(\"urn:\", STR(?x)))",
    "ABS(?x)",
    "CEIL(?x)",
    "FLOOR(?x)",
    "ROUND(?x)",
    "CONCAT(?x, \"a\")",
    "SUBSTR(?x, 2)",
    "STRLEN(?x)",
    "REPLACE(?x, \"t\", \"T\")",
    "UCASE(?x)",
    "LCASE(?x)",
    "ENCODE_FOR_URI(?x)",
    "CONTAINS(?x, \"t\")",
    "STRSTARTS(?x, \"t\")",
    "STRENDS(?x, \"t\")",
    "STRBEFORE(?x, \"x\")",
    "STRAFTER(?x, \"e\")",
    "YEAR(?x)",
    "MONTH(?x)",
    "DAY(?x)",
    "HOURS(?x)",
    "MINUTES(?x)",
    "SECONDS(?x)",
    #[cfg(feature = "sep-0002")]
    "TIMEZONE(?x)",
    "TZ(?x)",
    "MD5(STR(?x))",
    "SHA1(STR(?x))",
    "SHA256(STR(?x))",
    "SHA384(STR(?x))",
    "SHA512(STR(?x))",
    "STRLANG(STR(?x), \"en-US\")",
    "isIRI(?x)",
    "isBLANK(?x)",
    "isLITERAL(?x)",
    "isNUMERIC(?x)",
    "REGEX(?x, \"t\")",
    "xsd:boolean(?x)",
    "xsd:integer(?x)",
    "xsd:decimal(?x)",
    "xsd:double(?x)",
    "xsd:float(?x)",
    "xsd:dateTime(?x)",
    #[cfg(feature = "sep-0002")]
    "xsd:date(?x)",
    #[cfg(feature = "sep-0002")]
    "xsd:time(?x)",
    #[cfg(feature = "sparql-12")]
    "isTRIPLE(?x)",
    #[cfg(feature = "sparql-12")]
    "LANGDIR(?x)",
    #[cfg(feature = "sparql-12")]
    "hasLANG(?x)",
    #[cfg(feature = "sparql-12")]
    "hasLANGDIR(?x)",
    #[cfg(feature = "sparql-12")]
    "STRLANGDIR(STR(?x), \"en\", \"ltr\")",
];

/// Expressions that can return a term which the value doesn't keep.
const EXACT: &[&str] = &[
    "?x",
    "\"01\"^^xsd:integer",
    "\"-0.0\"^^xsd:double",
    "\"1.0\"^^xsd:decimal",
    "1e0",
    "\"+INF\"^^xsd:float",
    "\"1\"^^xsd:boolean",
    "\"1\"^^xsd:long",
    "\"2020-01-01T00:00:00.0Z\"^^xsd:dateTime",
    "COALESCE(?x + 1, \"01\"^^xsd:integer)",
    "IF(true, ?x, 1)",
    "IF(BOUND(?x), \"01\"^^xsd:integer, 1 + 1)",
    "IF(isIRI(?x), 1 + 1, ?x)",
    "COALESCE(?x, 1)",
    "COALESCE(?x + 1, ?x)",
    "COALESCE(IF(isIRI(?x), 1 + 1, ?x), 2)",
    "STRDT(STR(?x), xsd:integer)",
    "IF(true, STRDT(\"01\", xsd:integer), 1 + 1)",
    "xsd:string(?x)",
    "<urn:keep>(?x)",
    "COALESCE(1/0, <urn:keep>(?x))",
    #[cfg(feature = "sparql-12")]
    "SUBJECT(TRIPLE(<urn:s>, <urn:p>, ?x))",
    #[cfg(feature = "sparql-12")]
    "PREDICATE(TRIPLE(<urn:s>, <urn:p>, ?x))",
    #[cfg(feature = "sparql-12")]
    "OBJECT(TRIPLE(<urn:s>, <urn:p>, ?x))",
    #[cfg(feature = "sparql-12")]
    "TRIPLE(<urn:s>, <urn:p>, ?x)",
];

/// Expressions with another result in each row or query.
const CHANGING: &[&str] = &[
    "RAND()",
    "NOW()",
    "UUID()",
    "STRUUID()",
    "BNODE()",
    "BNODE(\"a\")",
];

fn values(query: &str) -> Vec<Option<Term>> {
    let query = SparqlParser::new()
        .parse_query(&format!("{PREFIXES}{query}"))
        .unwrap_or_else(|error| panic!("{query}: {error}"));
    let data = Dataset::new();
    let evaluator = QueryEvaluator::new()
        .with_custom_function(NamedNode::new_unchecked(KEEP), |terms| {
            terms.first().cloned()
        });
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(&data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    rows.map(|row| row.unwrap().get("v").cloned()).collect()
}

fn exact(expression: &str) -> bool {
    let query = SparqlParser::new()
        .parse_query(&format!(
            "{PREFIXES}SELECT * {{ BIND({expression} AS ?v) }}"
        ))
        .unwrap();
    let spargebra::Query::Select { pattern, .. } = query else {
        panic!("expected SELECT")
    };
    let GraphPattern::Project { inner, .. } = pattern else {
        panic!("expected a projection")
    };
    let GraphPattern::Extend { expression, .. } = *inner else {
        panic!("expected BIND")
    };
    let parsed: Parsed = expression;
    let optimized = sparopt::algebra::GraphPattern::from(&GraphPattern::Extend {
        inner: Box::default(),
        variable: oxrdf::Variable::new_unchecked("v"),
        expression: parsed,
    });
    let sparopt::algebra::GraphPattern::Extend { expression, .. } = optimized else {
        panic!("expected BIND")
    };
    let expression: Expression = expression;
    can_return_exact_term(&expression, &mut |name| name.as_str() == KEEP)
}

#[test]
fn an_expression_keeps_its_term_only_if_the_value_loses_it() {
    for expression in CALCULATED.iter().chain(CHANGING) {
        assert!(!exact(expression), "{expression}");
    }
    for expression in EXACT {
        assert!(exact(expression), "{expression}");
    }
}

#[test]
fn aggregates_give_the_term_of_the_expression() {
    for expression in CALCULATED.iter().chain(EXACT) {
        for value in VALUES {
            let pattern = format!("VALUES ?x {{ {value} }}");
            let term = values(&format!(
                "SELECT ?v {{ {pattern} BIND({expression} AS ?v) }}"
            ));
            let name = format!("{expression} for {value}");
            for aggregate in ["SAMPLE", "MIN", "MAX"] {
                let found = values(&format!(
                    "SELECT ({aggregate}({expression}) AS ?v) {{ {pattern} }}"
                ));
                assert_eq!(found, term, "{aggregate} of {name}");
            }
            let text = values(&format!(
                "SELECT (STR(?t) AS ?v) {{ {pattern} BIND({expression} AS ?t) }}"
            ));
            if text != [None] {
                for distinct in ["", "DISTINCT "] {
                    let found = values(&format!(
                        "SELECT (GROUP_CONCAT({distinct}{expression}) AS ?v) {{ {pattern} }}"
                    ));
                    assert_eq!(found, text, "GROUP_CONCAT({distinct}) of {name}");
                }
            }
        }
    }
}

#[test]
fn distinct_aggregates_leave_out_the_terms_that_select_distinct_leaves_out() {
    let all = VALUES.join(" ");
    for expression in CALCULATED.iter().chain(EXACT) {
        let rows = |distinct: &str| {
            values(&format!(
                "SELECT {distinct} ?v {{ VALUES ?x {{ {all} }} BIND({expression} AS ?v) FILTER(BOUND(?v)) }}"
            ))
        };
        // Only the values without an error, as an error ends GROUP_CONCAT.
        let pattern = format!(
            "VALUES ?x {{ {all} }} FILTER(BOUND(?x) && COALESCE(STR({expression}), \"none\") != \"none\")"
        );
        let expected = Literal::from(i64::try_from(rows("DISTINCT").len()).unwrap());
        let count = values(&format!(
            "SELECT (COUNT(DISTINCT {expression}) AS ?v) {{ VALUES ?x {{ {all} }} }}"
        ));
        assert_eq!(count, [Some(expected.into())], "COUNT of {expression}");
        if expression.starts_with("TRIPLE") {
            continue; // STR of a triple is an error.
        }
        let texts = values(&format!(
            "SELECT (GROUP_CONCAT(DISTINCT {expression}; separator=\"|\") AS ?v) {{ {pattern} }}"
        ));
        let Some(Some(Term::Literal(texts))) = texts.first() else {
            panic!("no text for {expression}")
        };
        let expected = values(&format!(
            "SELECT ?v {{ {{ SELECT DISTINCT ?t {{ {pattern} BIND({expression} AS ?t) }} }} BIND(STR(?t) AS ?v) }}"
        ))
        .into_iter()
        .map(|term| match term {
            Some(Term::Literal(text)) => text.destruct().0,
            term => panic!("{term:?}"),
        })
        .collect::<Vec<_>>()
        .join("|");
        assert_eq!(texts.value(), expected, "GROUP_CONCAT of {expression}");
    }
}

#[test]
fn distinct_aggregates_know_two_zeros_and_one_nan() {
    let rows = "VALUES ?x { 0.0e0 -0.0e0 0.0e0 -0.0e0 \"NaN\"^^xsd:double \"NaN\"^^xsd:double 1.0e0 1.0e0 }";
    for expression in ["?x", "?x * 1.0e0", "xsd:float(?x)", "IF(true, ?x, 1)"] {
        let distinct = values(&format!(
            "SELECT DISTINCT ?v {{ {rows} BIND({expression} AS ?v) }}"
        ));
        assert_eq!(distinct.len(), 4, "{expression}: {distinct:?}");
        let count = values(&format!(
            "SELECT (COUNT(DISTINCT {expression}) AS ?v) {{ {rows} }}"
        ));
        assert_eq!(
            count,
            [Some(Literal::from(4).into())],
            "COUNT of {expression}"
        );
        let texts = values(&format!(
            "SELECT (GROUP_CONCAT(DISTINCT {expression}; separator=\"|\") AS ?v) {{ {rows} }}"
        ));
        let expected = Literal::from("0|-0|NaN|1");
        let texts = match texts.as_slice() {
            [Some(Term::Literal(text))] => text
                .value()
                .replace(".0", "")
                .replace("E0", "")
                .replace("e0", ""),
            _ => panic!("{texts:?}"),
        };
        assert_eq!(texts, expected.value(), "GROUP_CONCAT of {expression}");
    }
}
