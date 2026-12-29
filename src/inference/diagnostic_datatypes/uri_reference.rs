//! owlrl's check of xsd:anyURI, which its documentation bases on the RFC for URIs.
//!
//! XML Schema 1.1 leaves the syntax of URIs out of the datatype, so the lexical space
//! doesn't have these rules (ADR 0095). owlrl also refuses a text that starts with
//! `?`, but RFC 3986 allows a reference with only a query.

use std::borrow::Cow;
use std::net::Ipv6Addr;

/// The characters whose compatibility form (NFKC) has one of `/?#@:`, which would
/// move the end of the host. From Unicode; Python's `urlsplit` refuses them there.
const HIDDEN_DELIMITERS: &[char] = &[
    '\u{2047}', '\u{2048}', '\u{2049}', '\u{2100}', '\u{2101}', '\u{2105}', '\u{2106}', '\u{2a74}',
    '\u{fe13}', '\u{fe16}', '\u{fe55}', '\u{fe56}', '\u{fe5f}', '\u{fe6b}', '\u{ff03}', '\u{ff0f}',
    '\u{ff1a}', '\u{ff1f}', '\u{ff20}',
];

/// Marks a text that one search goes through, so that the tests can count the work.
fn scan(text: &str) -> &str {
    #[cfg(test)]
    tests::SCANNED.with(|scanned| scanned.set(scanned.get() + text.len()));
    text
}

/// Whether owlrl accepts the text, except that a leading `?` is right.
pub(super) fn accepted(text: &str) -> bool {
    let (scheme, rest) = split_scheme(text);
    if !authority(&rest).is_none_or(host_is_valid) {
        return false;
    }
    if scheme {
        return true;
    }
    match text.as_bytes() {
        [b':', ..] => false,
        [b'%', high, low, ..] => high.is_ascii_hexdigit() && low.is_ascii_hexdigit(),
        [b'%', ..] => false,
        _ => true,
    }
}

/// Whether there is a scheme, and the text after it. As `urlsplit` does, this leaves
/// out control characters and spaces at the start, and tabs and line ends anywhere.
fn split_scheme(text: &str) -> (bool, Cow<'_, str>) {
    let text = scan(text).trim_start_matches(|c| c <= ' ');
    let text = if scan(text).bytes().any(|byte| b"\t\r\n".contains(&byte)) {
        // bounded: one scalar lexical value.
        Cow::Owned(scan(text).replace(['\t', '\r', '\n'], ""))
    } else {
        Cow::Borrowed(text)
    };
    let end = scan(&text).find(':').filter(|end| {
        let scheme = scan(&text[..*end]).as_bytes();
        scheme.first().is_some_and(u8::is_ascii_alphabetic)
            && scheme
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(byte))
    });
    match (end, text) {
        (Some(end), Cow::Borrowed(text)) => (true, Cow::Borrowed(&text[end + 1..])),
        (Some(end), Cow::Owned(text)) => (true, Cow::Owned(text[end + 1..].to_owned())),
        (None, text) => (false, text),
    }
}

/// The part between `//` and the path, query or fragment.
fn authority(text: &str) -> Option<&str> {
    scan(text.strip_prefix("//")?).split(['/', '?', '#']).next()
}

fn host_is_valid(authority: &str) -> bool {
    if !scan(authority).is_ascii() && scan(authority).contains(HIDDEN_DELIMITERS) {
        return false;
    }
    if !scan(authority).contains(['[', ']']) {
        return true;
    }
    let host = scan(authority)
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    // Brackets hold the whole host, and only a port can follow.
    host.strip_prefix('[')
        .and_then(|host| scan(host).split_once(']'))
        .is_some_and(|(address, port)| {
            (port.is_empty() || port.starts_with(':')) && address_is_valid(address)
        })
}

fn address_is_valid(address: &str) -> bool {
    if let Some(future) = address.strip_prefix(['v', 'V']) {
        return scan(future).split_once('.').is_some_and(|(version, rest)| {
            !version.is_empty()
                && !rest.is_empty()
                && scan(version).bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    }
    let (address, zone) = match scan(address).split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (address, None),
    };
    zone.is_none_or(|zone| !zone.is_empty() && !scan(zone).contains('%'))
        && scan(address).parse::<Ipv6Addr>().is_ok()
}

#[cfg(test)]
#[path = "uri_reference_tests.rs"]
mod tests;
