//! Values that a function in JavaScript or Python gives back, in the syntax of their datatype.
//!
//! Python writes some values in its own way. The code that wraps a function in JavaScript
//! builds a literal from `str(value)` and the function's `sh:returnType`, so `true` arrives as
//! `"True"^^xsd:boolean`. RDFLib reads that as true. The engine follows XML Schema, for which it
//! is no boolean at all, and a filter that calls the function would find nothing.
//!
//! Only what a function returns is rewritten. The same literal in the data stays as it is.
use pyshacl_turbo_engine::oxigraph::model::vocab::xsd;
use pyshacl_turbo_engine::oxigraph::model::*;

/// Exponents up to here are written out: enough for each `float`, and never a huge text.
const MAX_EXPONENT: i32 = 400;

/// What a function returned for these arguments.
///
/// It may give back a term of the data, which has to stay the same term. The engine reads an
/// infinite number or NaN in Python's spelling, so there the argument stays as it is. It can't
/// read such a boolean or decimal, and the function may have made an equal one of its own: a
/// filter would miss it.
pub(crate) fn returned(term: Term, arguments: &[Option<Term>]) -> Term {
    let readable = matches!(&term, Term::Literal(literal)
        if [xsd::DOUBLE, xsd::FLOAT].contains(&literal.datatype()));
    if readable && arguments.iter().flatten().any(|argument| *argument == term) {
        term
    } else {
        in_rdf_syntax(term)
    }
}

/// The same value as XML Schema writes it, if Python has a spelling of its own for it.
pub(super) fn in_rdf_syntax(term: Term) -> Term {
    match term {
        Term::Literal(literal) => rewritten(&literal).unwrap_or(literal).into(),
        other => other,
    }
}

fn rewritten(literal: &Literal) -> Option<Literal> {
    let datatype = literal.datatype();
    let text = literal.value();
    if datatype == xsd::BOOLEAN {
        return match text {
            "True" => Some(true.into()),
            "False" => Some(false.into()),
            _ => None,
        };
    }
    if datatype == xsd::DOUBLE || datatype == xsd::FLOAT {
        return Some(Literal::new_typed_literal(not_finite(text)?, datatype));
    }
    if datatype == xsd::DECIMAL {
        // An infinite number or NaN has no decimal. SHACL-JS, section 8.2, gives no result for
        // it, so it stays a value that no filter accepts.
        return Some(Literal::new_typed_literal(
            without_exponent(text)?,
            datatype,
        ));
    }
    None
}

fn not_finite(text: &str) -> Option<&'static str> {
    match text {
        "inf" => Some("INF"),
        "-inf" => Some("-INF"),
        "nan" => Some("NaN"),
        _ => None,
    }
}

/// `1e-07` as `0.0000001`: a decimal has no exponent in XML Schema.
fn without_exponent(text: &str) -> Option<String> {
    let (number, exponent) = text.split_once(['e', 'E'])?;
    let exponent: i32 = exponent.parse().ok()?;
    let (sign, number) = match number.strip_prefix('-') {
        Some(number) => ("-", number),
        None => ("", number),
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let digits = format!("{whole}{fraction}");
    if exponent.abs() > MAX_EXPONENT
        || whole.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let point = i32::try_from(whole.len()).ok()? + exponent;
    Some(if let Ok(point @ 1..) = usize::try_from(point) {
        if point >= digits.len() {
            format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
        } else {
            format!("{sign}{}.{}", &digits[..point], &digits[point..])
        }
    } else {
        let zeros = usize::try_from(-point).ok()?;
        format!("{sign}0.{}{digits}", "0".repeat(zeros))
    })
}
