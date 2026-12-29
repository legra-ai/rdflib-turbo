use super::unicode;

/// Python int lexical scanner; retained text is bounded by this one literal.
pub(super) fn digits(text: &str, limit: usize) -> Option<(bool, String)> {
    let text = text.trim_matches(whitespace);
    let negative = text.starts_with('-');
    let text = text.strip_prefix(['-', '+']).unwrap_or(text);
    let mut output = String::new(); // bounded: at most the scalar literal's byte length.
    let mut previous_digit = false;
    for ch in text.chars() {
        if ch == '_' {
            if !previous_digit {
                return None;
            }
            previous_digit = false;
            continue;
        }
        output.push(char::from(b'0' + unicode::decimal(ch)?));
        previous_digit = true;
    }
    if !previous_digit || (limit != 0 && output.len() > limit) {
        return None;
    }
    Some((negative, output))
}

pub(super) fn whitespace(ch: char) -> bool {
    if ch.is_ascii() {
        matches!(ch, ' ' | '\t'..='\r')
    } else {
        unicode::whitespace(ch)
    }
}

/// Default CPython binary64 conversion; no AltXSD numeric bounds apply.
pub(crate) fn float_value(text: &str) -> Option<f64> {
    let mut value = String::new(); // bounded: this one scalar lexical value.
    let mut chars = text.trim_matches(whitespace).chars().peekable();
    let mut previous_digit = false;
    while let Some(ch) = chars.next() {
        if let Some(digit) = unicode::decimal(ch) {
            value.push(char::from(b'0' + digit));
            previous_digit = true;
        } else if ch == '_' {
            if !previous_digit
                || !chars
                    .peek()
                    .is_some_and(|&next| unicode::decimal(next).is_some())
            {
                return None;
            }
            previous_digit = false;
        } else {
            value.push(ch);
            previous_digit = false;
        }
    }
    value.parse().ok()
}
