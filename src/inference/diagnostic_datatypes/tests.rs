use super::*;
use oxigraph::model::{Literal, NamedNode};
use serde::Deserialize;

fn typed(value: &str, kind: &str) -> Literal {
    Literal::new_typed_literal(
        value,
        NamedNode::new_unchecked(format!("http://www.w3.org/2001/XMLSchema#{kind}")),
    )
}

#[test]
fn lexical_context_is_owned_send_and_scalar_lookups_work_detached() {
    pyo3::Python::initialize();
    pyo3::Python::attach(|py| {
        let context = LexicalContext::capture(py).unwrap();
        py.detach(move || {
            std::thread::spawn(move || {
                assert_eq!(
                    check(&typed("12", "integer"), &context),
                    LexicalResult::Valid
                );
                assert!(unicode::word('β'));
                assert!(unicode::word('²'));
                assert!(unicode::whitespace('\u{1c}'));
                assert!(!unicode::word('!'));
            })
            .join()
            .unwrap()
        });
    });
}

#[test]
fn scalar_tables_match_running_interpreter() {
    use pyo3::prelude::*;
    pyo3::Python::initialize();
    pyo3::Python::attach(|py| {
        let module = py.import("unicodedata").unwrap();
        // bounded: fixed regression alphabet, including newer Nd and non-Nd numeric characters.
        for ch in [
            '0',
            '١',
            '９',
            '\u{1e4f0}',
            '²',
            '½',
            'β',
            '中',
            '_',
            '\u{1c}',
            '\u{a0}',
            '!',
        ] {
            let value = ch.to_string();
            let string = pyo3::types::PyString::new(py, &value);
            let expected: Option<u8> = module
                .call_method1("decimal", (&value, py.None()))
                .unwrap()
                .extract()
                .unwrap();
            assert_eq!(unicode::decimal(ch), expected, "decimal {ch}");
            let word: bool = string.call_method0("isalnum").unwrap().extract().unwrap();
            assert_eq!(unicode::word(ch), word || ch == '_', "word {ch}");
            let whitespace: bool = string.call_method0("isspace").unwrap().extract().unwrap();
            assert_eq!(unicode::whitespace(ch), whitespace, "space {ch}");
        }
    });
}

#[test]
fn datatypes_of_another_namespace_are_not_checked() {
    let context = LexicalContext::default();
    for datatype in [
        "urn:datatype:integer",
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#integer",
        "http://www.w3.org/2001/XMLSchema#XMLLiteral",
    ] {
        let literal = Literal::new_typed_literal("bad lexical", NamedNode::new_unchecked(datatype));
        assert_eq!(check(&literal, &context), LexicalResult::Valid);
    }
}

#[test]
fn only_the_exact_rdflib_spellings_of_non_finite_values_are_accepted() {
    let context = LexicalContext::default();
    for kind in ["double", "float"] {
        for text in ["inf", "-inf", "nan", "INF", "+INF", "-INF", "NaN"] {
            let result = check(&typed(text, kind), &context);
            assert_eq!(result, LexicalResult::Valid, "{kind} {text}");
        }
        for text in [
            "Inf", "+inf", "infinity", "Infinity", "NAN", "Nan", "-nan", " inf",
        ] {
            let result = check(&typed(text, kind), &context);
            assert_eq!(result, LexicalResult::Diagnostic, "{kind} {text}");
        }
    }
    for text in ["inf", "-inf", "nan"] {
        let result = check(&typed(text, "decimal"), &context);
        assert_eq!(result, LexicalResult::Diagnostic, "decimal {text}");
    }
}

#[derive(Deserialize)]
struct ContextFixture {
    precision: usize,
    rounding: String,
    emin: i64,
    emax: i64,
    clamp: u8,
    traps: [bool; 7],
    kind: String,
    lexical: String,
    raised_flags: Vec<String>,
}

#[test]
fn status_flags_follow_the_callers_context_and_validity_does_not() {
    use super::context::{DecimalContext, Rounding};
    // bounded: three fixed reference fixture sets.
    for file in [
        include_str!("float-contexts.jsonl"),
        include_str!("double-contexts.jsonl"),
        include_str!("decimal-contexts.jsonl"),
    ] {
        for (index, line) in file.lines().enumerate() {
            let fixture: ContextFixture = serde_json::from_str(line).unwrap();
            let rounding = match fixture.rounding.as_str() {
                "ROUND_CEILING" => Rounding::Ceiling,
                "ROUND_DOWN" => Rounding::Down,
                "ROUND_FLOOR" => Rounding::Floor,
                "ROUND_HALF_DOWN" => Rounding::HalfDown,
                "ROUND_HALF_EVEN" => Rounding::HalfEven,
                "ROUND_HALF_UP" => Rounding::HalfUp,
                "ROUND_UP" => Rounding::Up,
                "ROUND_05UP" => Rounding::ZeroFiveUp,
                _ => panic!("unknown fixture rounding"),
            };
            let context = LexicalContext {
                decimal: DecimalContext {
                    precision: fixture.precision,
                    rounding,
                    emin: fixture.emin,
                    emax: fixture.emax,
                    clamp: fixture.clamp != 0,
                    traps: fixture.traps,
                    signals: Default::default(),
                },
                ..Default::default()
            };
            let literal = typed(&fixture.lexical, &fixture.kind);
            // XSD knows no precision, rounding or traps (ADR 0095).
            let expected = check(&literal, &LexicalContext::default());
            assert_eq!(
                check(&literal, &context),
                expected,
                "{} context fixture {}: {} {} precision {}",
                fixture.kind,
                index + 1,
                fixture.lexical,
                fixture.rounding,
                fixture.precision
            );
            for (index, signal) in [
                "InvalidOperation",
                "Inexact",
                "Rounded",
                "Subnormal",
                "Underflow",
                "Overflow",
                "Clamped",
            ]
            .into_iter()
            .enumerate()
            {
                assert_eq!(
                    context.decimal.signals.snapshot() & (1 << index) != 0,
                    fixture.raised_flags.iter().any(|raised| raised == signal),
                    "{} context fixture {}: {} {} signal {signal}",
                    fixture.kind,
                    index + 1,
                    fixture.lexical,
                    fixture.rounding,
                );
            }
        }
    }
}

#[derive(Deserialize)]
struct CardinalityFixture {
    datatype: String,
    lexical: String,
    invalid_trap: bool,
    expected: String,
}

#[test]
fn cardinality_zero_uses_rdflib_values_separately_from_alt_diagnostics() {
    for line in include_str!("cardinality-zero.jsonl").lines() {
        let fixture: CardinalityFixture = serde_json::from_str(line).unwrap();
        let mut context = LexicalContext::default();
        context.decimal.traps[context::INVALID] = fixture.invalid_trap;
        let literal =
            Literal::new_typed_literal(fixture.lexical, NamedNode::new_unchecked(fixture.datatype));
        let expected = if fixture.expected == "InvalidComparison" {
            Err(LexicalFailure::DecimalInvalidComparison)
        } else {
            Ok(fixture.expected == "true")
        };
        assert_eq!(cardinality_zero(&literal, &context), expected, "{literal}");
    }
}

#[test]
fn unicode_scalar_imports_remain_available_on_detached_workers() {
    pyo3::Python::initialize();
    pyo3::Python::attach(|py| {
        py.detach(|| {
            std::thread::spawn(|| {
                assert!(unicode::word('\u{2167}'));
                assert!(unicode::word('\u{4e2d}'));
                assert!(unicode::whitespace('\u{202f}'));
                assert!(!unicode::whitespace('\u{200b}'));
                assert!(!unicode::word('\u{200b}'));
            })
            .join()
            .unwrap()
        });
    });
}
