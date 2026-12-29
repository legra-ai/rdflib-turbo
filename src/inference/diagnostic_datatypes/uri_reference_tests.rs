use std::cell::Cell;

use super::accepted;

thread_local! {
    /// How much text the searches of this thread went through.
    pub(super) static SCANNED: Cell<usize> = const { Cell::new(0) };
}

/// Texts that owlrl 7.6.2 accepts, and those that start with `?`.
const VALID: &[&str] = &[
    "",
    "http://example.org/a",
    "a",
    "a:b",
    "1:a",
    "a b",
    " :a",
    "a%zz",
    "%41",
    "%4aB",
    "http://%zz",
    "http://a b",
    "?",
    "?x",
    "?x=1&y",
    "//",
    "#",
    "\u{e9}",
    "http://[::1]",
    "http://[::1]:80/x",
    "http://me@[fe80::1%eth0]/",
    "http://[v1.a:b]/",
    "http://[::ffff:1.2.3.4]",
    "/[",
    "a[",
    "http://a/\u{ff0f}",
];

const INVALID: &[&str] = &[
    ":",
    ":a",
    "::",
    "%",
    "%z",
    "%4",
    "%zz",
    "%4z",
    "http://[",
    "http://]",
    "//[x",
    " //[x",
    "ht\ntp://[x",
    "http://[]",
    "http://[x]",
    "http://[1.2.3.4]",
    "http://[::1]x",
    "http://a[::1]",
    "http://[::1%]",
    "http://[v.a]",
    "http://[v1.]",
    "http://[:::]",
    "http://a\u{ff0f}b",
    "//a\u{2100}b",
];

#[test]
fn uri_references_are_judged_as_in_owlrl_except_for_a_leading_query() {
    for text in VALID {
        assert!(accepted(text), "{text:?} is accepted");
    }
    for text in INVALID {
        assert!(!accepted(text), "{text:?} is refused");
    }
}

#[test]
fn a_text_of_double_length_takes_double_work() {
    let work = |text: String| {
        SCANNED.set(0);
        accepted(&text);
        SCANNED.get()
    };
    // Each part repeats what one of the searches looks for.
    for start in [
        "", "urn:", "//", "//[", "//[v1.", "//[::1%", "//@[::1]", ":", "\t",
    ] {
        for part in [
            "a", ":", "@", "[", "]", "%", ".", "/", " ", "\t", "\u{e9}", "\u{ff0f}",
        ] {
            let [one, two] = [1000, 2000].map(|size| work(format!("{start}{}", part.repeat(size))));
            assert!(
                one >= 1000 && two <= 2 * one + 100,
                "{start}{part}: {one}, {two}"
            );
        }
    }
}
