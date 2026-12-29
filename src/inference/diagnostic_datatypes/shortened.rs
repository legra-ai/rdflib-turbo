//! Shorter texts that are in a lexical space exactly when the original is.
//!
//! The datatype library doesn't read more than 1 MiB, and it computes the exact value,
//! which takes a minute for a million digits. Most of those digits don't decide
//! whether the text is valid; it is enough that they are digits.

use std::borrow::Cow;

use xsd_datatypes::XsdNumericDatatype;

/// Texts up to this length are judged as they are. No valid text is longer than this
/// after it has been shortened.
const SHORT: usize = 64;

/// Digits that decide every range of the integer datatypes; the largest has 20.
const DECISIVE_DIGITS: usize = 40;

/// The number with fewer digits, or `None` when the text is certainly invalid.
pub(super) fn number(datatype: XsdNumericDatatype, lexical: &str) -> Option<Cow<'_, str>> {
    use XsdNumericDatatype::{Decimal, Double, Float};
    if lexical.len() <= SHORT {
        return Some(Cow::Borrowed(lexical));
    }
    if matches!(datatype, Double | Float) {
        return floating(lexical).map(Cow::Owned);
    }
    let (sign, unsigned) = sign(lexical, &['+', '-']);
    let (whole, fraction) = match datatype {
        Decimal => unsigned.split_once('.').unwrap_or((unsigned, "")),
        _ => (unsigned, ""),
    };
    if digits(whole) < whole.len() || digits(fraction) < fraction.len() {
        return None;
    }
    let significant = whole.trim_start_matches('0');
    let decisive = &significant[..significant.len().min(DECISIVE_DIGITS)];
    Some(Cow::Owned(format!("{sign}0{decisive}")))
}

/// Every size of number is valid, so one digit stands for each row of digits.
fn floating(lexical: &str) -> Option<String> {
    let mut short = String::with_capacity(SHORT);
    let mut after_digit = false;
    for character in lexical.chars() {
        let digit = character.is_ascii_digit();
        if !(digit && after_digit) {
            if short.len() >= SHORT {
                return None;
            }
            short.push(character);
        }
        after_digit = digit;
    }
    Some(short)
}

/// The date or time with a shorter year and fraction of a second, or `None` when the
/// text is certainly invalid.
pub(super) fn calendar(lexical: &str) -> Option<Cow<'_, str>> {
    if lexical.len() <= SHORT {
        return Some(Cow::Borrowed(lexical));
    }
    let (sign, unsigned) = sign(lexical, &['-']);
    let (year, rest) = unsigned.split_at(digits(unsigned));
    // The first digit can't be 0 in a long year. The last four decide whether it is a
    // leap year, because 10,000 is a multiple of 400.
    let (first, last) = if year.len() > 5 {
        (&year[..1], &year[year.len() - 4..])
    } else {
        ("", year)
    };
    let (head, point, fraction, tail) = match rest.split_once('.') {
        Some((head, tail)) => {
            let (fraction, tail) = tail.split_at(digits(tail));
            (head, ".", fraction, tail)
        }
        None => (rest, "", "", ""),
    };
    // 24:00:00 allows only zeros here.
    let fraction = if fraction.len() <= 1 {
        fraction
    } else if fraction.bytes().all(|digit| digit == b'0') {
        "0"
    } else {
        "1"
    };
    let parts = [sign, first, last, head, point, fraction, tail];
    let length: usize = parts.iter().map(|part| part.len()).sum();
    (length <= SHORT).then(|| Cow::Owned(parts.concat()))
}

/// The sign, if there is one, and the rest.
fn sign<'a>(lexical: &'a str, signs: &[char]) -> (&'a str, &'a str) {
    lexical.split_at(usize::from(lexical.starts_with(signs)))
}

/// The number of ASCII digits that the text starts with.
fn digits(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}
