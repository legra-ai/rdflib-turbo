//! Integers beyond 64 bits and decimals beyond the range or scale of [`Decimal`].
//!
//! `ExpressionTerm` keeps such a literal as `OtherTypedLiteral`. The operators come here
//! only for such a literal, or when the result of the fixed-size arithmetic overflows.
use crate::dataset::{ExpressionTerm, parse_typed_literal};
use bigdecimal::num_bigint::Sign;
use bigdecimal::{BigDecimal, RoundingMode};
use oxrdf::NamedNodeRef;
use oxrdf::vocab::xsd;
use oxsdatatypes::{Decimal, Double, Float};
use std::cmp::Ordering;

/// Digits after the decimal point of a quotient, as in [`Decimal`].
const QUOTIENT_SCALE: i64 = 18;

#[derive(Clone, Copy)]
pub enum Operation {
    Add,
    Subtract,
    Multiply,
    Divide,
}

#[derive(Clone)]
enum BigNumber {
    Integer(BigDecimal),
    Decimal(BigDecimal),
    Float(Float),
    Double(Double),
}

impl BigNumber {
    fn new(term: &ExpressionTerm) -> Option<Self> {
        Some(match term {
            ExpressionTerm::IntegerLiteral(value) => {
                Self::Integer(BigDecimal::from(i64::from(*value)))
            }
            ExpressionTerm::DecimalLiteral(value) => Self::Decimal(exact_decimal(*value)),
            ExpressionTerm::FloatLiteral(value) => Self::Float(*value),
            ExpressionTerm::DoubleLiteral(value) => Self::Double(*value),
            ExpressionTerm::OtherTypedLiteral { value, datatype } => {
                let (value, is_integer) = parse(value, datatype.as_ref())?;
                if is_integer {
                    Self::Integer(value)
                } else {
                    Self::Decimal(value)
                }
            }
            _ => return None,
        })
    }

    fn exact(&self) -> Option<&BigDecimal> {
        match self {
            Self::Integer(value) | Self::Decimal(value) => Some(value),
            Self::Float(_) | Self::Double(_) => None,
        }
    }

    fn to_float(&self) -> Float {
        match self {
            Self::Integer(value) | Self::Decimal(value) => value
                .to_plain_string()
                .parse::<f32>()
                .unwrap_or(f32::NAN)
                .into(),
            Self::Float(value) => *value,
            Self::Double(value) => (*value).into(),
        }
    }

    fn to_double(&self) -> Double {
        match self {
            Self::Integer(value) | Self::Decimal(value) => value
                .to_plain_string()
                .parse::<f64>()
                .unwrap_or(f64::NAN)
                .into(),
            Self::Float(value) => (*value).into(),
            Self::Double(value) => *value,
        }
    }
}

/// Numeric type promotion: decimal to float to double.
fn partial_cmp(a: &BigNumber, b: &BigNumber) -> Option<Ordering> {
    if let (Some(a), Some(b)) = (a.exact(), b.exact()) {
        Some(a.cmp(b))
    } else if matches!(
        (a, b),
        (BigNumber::Double(_), _) | (_, BigNumber::Double(_))
    ) {
        a.to_double().partial_cmp(&b.to_double())
    } else {
        a.to_float().partial_cmp(&b.to_float())
    }
}

/// Is this a valid number that `ExpressionTerm` has no variant for?
#[inline]
pub fn is_big_number(term: &ExpressionTerm) -> bool {
    matches!(term, ExpressionTerm::OtherTypedLiteral { value, datatype }
        if parse(value, datatype.as_ref()).is_some())
}

/// Compare two numbers of which at least one is big; None for all other operands.
#[inline]
pub fn compare(
    a: &ExpressionTerm,
    b: &ExpressionTerm,
    accepts: impl Fn(Ordering) -> bool,
) -> Option<bool> {
    if have_fixed_size(a, b) {
        return None;
    }
    let (a, b) = operands(a, b)?;
    Some(partial_cmp(&a, &b).is_some_and(accepts))
}

/// An integer of any size as an i64: a larger one becomes the largest i64, a smaller one
/// the smallest. No text is so long that this changes a position in it.
pub fn saturating_integer(term: &ExpressionTerm) -> Option<i64> {
    if let ExpressionTerm::IntegerLiteral(value) = term {
        return Some((*value).into());
    }
    let BigNumber::Integer(value) = BigNumber::new(term)? else {
        return None;
    };
    Some(if value.sign() == Sign::Minus {
        i64::MIN
    } else {
        i64::MAX
    })
}

/// Calculate with two numbers of which at least one is big; None for all other operands.
#[inline]
pub fn calculate(
    a: &ExpressionTerm,
    b: &ExpressionTerm,
    operation: Operation,
) -> Option<ExpressionTerm> {
    if have_fixed_size(a, b) {
        return None;
    }
    calculate_big(a, b, operation)
}

#[cold]
#[inline(never)]
fn calculate_big(
    a: &ExpressionTerm,
    b: &ExpressionTerm,
    operation: Operation,
) -> Option<ExpressionTerm> {
    let (a, b) = operands(a, b)?;
    apply(&a, &b, operation)
}

/// Calculate with two numbers whose fixed-size result overflows.
pub fn calculate_overflow(
    a: impl Into<Decimal>,
    b: impl Into<Decimal>,
    operation: Operation,
    is_integer: bool,
) -> Option<ExpressionTerm> {
    let kind = if is_integer {
        BigNumber::Integer
    } else {
        BigNumber::Decimal
    };
    apply(
        &kind(exact_decimal(a.into())),
        &kind(exact_decimal(b.into())),
        operation,
    )
}

pub fn negate(term: &ExpressionTerm) -> Option<ExpressionTerm> {
    match BigNumber::new(term)? {
        BigNumber::Integer(value) => Some(exact_term(&-value, true)),
        BigNumber::Decimal(value) => Some(exact_term(&-value, false)),
        BigNumber::Float(_) | BigNumber::Double(_) => None,
    }
}

pub fn absolute(term: &ExpressionTerm) -> Option<ExpressionTerm> {
    match BigNumber::new(term)? {
        BigNumber::Integer(value) => Some(exact_term(&value.abs(), true)),
        BigNumber::Decimal(value) => Some(exact_term(&value.abs(), false)),
        BigNumber::Float(_) | BigNumber::Double(_) => None,
    }
}

/// Round a big number to an integral value, and keep its type.
pub fn round(term: &ExpressionTerm, mode: RoundingMode) -> Option<ExpressionTerm> {
    match BigNumber::new(term)? {
        BigNumber::Integer(value) => Some(exact_term(&value, true)),
        BigNumber::Decimal(value) => {
            // fn:round takes the larger value of two that are equally near.
            let mode = if mode == RoundingMode::HalfUp && value.sign() == Sign::Minus {
                RoundingMode::HalfDown
            } else {
                mode
            };
            Some(exact_term(&value.with_scale_round(0, mode), false))
        }
        BigNumber::Float(_) | BigNumber::Double(_) => None,
    }
}

pub fn cast_to_double(term: &ExpressionTerm) -> Option<Double> {
    is_big_number(term).then(|| BigNumber::new(term).map(|value| value.to_double()))?
}

pub fn cast_to_float(term: &ExpressionTerm) -> Option<Float> {
    is_big_number(term).then(|| BigNumber::new(term).map(|value| value.to_float()))?
}

/// The exact value of a big number, for sorting.
pub fn exact_value(term: &ExpressionTerm) -> Option<BigDecimal> {
    let ExpressionTerm::OtherTypedLiteral { value, datatype } = term else {
        return None;
    };
    Some(parse(value, datatype.as_ref())?.0)
}

pub fn exact_decimal(value: Decimal) -> BigDecimal {
    // Decimal encodes a signed integer in units of 10^-18.
    BigDecimal::new(i128::from_be_bytes(value.to_be_bytes()).into(), 18)
}

/// A total order in which NaN is last.
pub fn cmp_exact_and_double(exact: &BigDecimal, double: Double) -> Ordering {
    let double = f64::from(double);
    match BigDecimal::try_from(double) {
        Ok(double) => exact.cmp(&double),
        Err(_) if double == f64::NEG_INFINITY => Ordering::Greater,
        Err(_) => Ordering::Less,
    }
}

/// Cast a string or a big number to xsd:integer or xsd:decimal; None for all other terms.
pub fn cast_to_exact(term: &ExpressionTerm, datatype: NamedNodeRef<'_>) -> Option<ExpressionTerm> {
    if let ExpressionTerm::StringLiteral(value) = term {
        let (value, is_integer) = parse(value.trim_matches([' ', '\t', '\r', '\n']), datatype)?;
        return Some(exact_term(&value, is_integer));
    }
    let value = exact_value(term)?;
    Some(if datatype == xsd::INTEGER {
        exact_term(&value.with_scale(0), true)
    } else {
        exact_term(&value, false)
    })
}

/// Neither operand can be a big number. This is all that ordinary values cost.
#[inline]
fn have_fixed_size(a: &ExpressionTerm, b: &ExpressionTerm) -> bool {
    !matches!(a, ExpressionTerm::OtherTypedLiteral { .. })
        && !matches!(b, ExpressionTerm::OtherTypedLiteral { .. })
}

#[cold]
#[inline(never)]
fn operands(a: &ExpressionTerm, b: &ExpressionTerm) -> Option<(BigNumber, BigNumber)> {
    Some((BigNumber::new(a)?, BigNumber::new(b)?))
}

fn apply(a: &BigNumber, b: &BigNumber, operation: Operation) -> Option<ExpressionTerm> {
    if let (Some(left), Some(right)) = (a.exact(), b.exact()) {
        let is_integer = matches!((a, b), (BigNumber::Integer(_), BigNumber::Integer(_)));
        return Some(match operation {
            Operation::Add => exact_term(&(left + right), is_integer),
            Operation::Subtract => exact_term(&(left - right), is_integer),
            Operation::Multiply => exact_term(&(left * right), is_integer),
            Operation::Divide => {
                if right.sign() == Sign::NoSign {
                    return None;
                }
                exact_term(&(left / right).with_scale(QUOTIENT_SCALE), false)
            }
        });
    }
    Some(
        if matches!(
            (a, b),
            (BigNumber::Double(_), _) | (_, BigNumber::Double(_))
        ) {
            let (a, b) = (a.to_double(), b.to_double());
            ExpressionTerm::DoubleLiteral(match operation {
                Operation::Add => a + b,
                Operation::Subtract => a - b,
                Operation::Multiply => a * b,
                Operation::Divide => a / b,
            })
        } else {
            let (a, b) = (a.to_float(), b.to_float());
            ExpressionTerm::FloatLiteral(match operation {
                Operation::Add => a + b,
                Operation::Subtract => a - b,
                Operation::Multiply => a * b,
                Operation::Divide => a / b,
            })
        },
    )
}

/// Use the fixed-size variant when the value fits.
fn exact_term(value: &BigDecimal, is_integer: bool) -> ExpressionTerm {
    let value = value.normalized().to_plain_string();
    let datatype = if is_integer {
        xsd::INTEGER
    } else {
        xsd::DECIMAL
    };
    parse_typed_literal(&value, datatype.as_str()).unwrap_or_else(|| {
        ExpressionTerm::OtherTypedLiteral {
            value,
            datatype: datatype.into_owned(),
        }
    })
}

/// The value of a valid xsd:decimal or a type derived from it, and whether it is an integer.
fn parse(value: &str, datatype: NamedNodeRef<'_>) -> Option<(BigDecimal, bool)> {
    let is_integer = match datatype {
        xsd::DECIMAL => false,
        xsd::INTEGER
        | xsd::UNSIGNED_LONG
        | xsd::NON_NEGATIVE_INTEGER
        | xsd::POSITIVE_INTEGER
        | xsd::NON_POSITIVE_INTEGER
        | xsd::NEGATIVE_INTEGER => true,
        // The other types have no values beyond 64 bits.
        _ => return None,
    };
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    if !digits.bytes().any(|byte| byte.is_ascii_digit())
        || !digits
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (byte == b'.' && !is_integer))
        || digits.bytes().filter(|byte| *byte == b'.').count() > 1
    {
        return None;
    }
    let value = value.parse::<BigDecimal>().ok()?;
    let sign = value.sign();
    let is_valid = match datatype {
        xsd::UNSIGNED_LONG => sign != Sign::Minus && value <= BigDecimal::from(u64::MAX),
        xsd::NON_NEGATIVE_INTEGER => sign != Sign::Minus,
        xsd::POSITIVE_INTEGER => sign == Sign::Plus,
        xsd::NON_POSITIVE_INTEGER => sign != Sign::Plus,
        xsd::NEGATIVE_INTEGER => sign == Sign::Minus,
        _ => true,
    };
    is_valid.then_some((value, is_integer))
}
