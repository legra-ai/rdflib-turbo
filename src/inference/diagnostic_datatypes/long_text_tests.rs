//! Texts around and beyond 1 MiB, where the datatype library stops reading.

use super::LexicalSpace;
use xsd_datatypes::{
    XsdAnyUriValue, XsdBase64BinaryValue, XsdCalendarDatatype, XsdHexBinaryValue, XsdStringDatatype,
};

const LIBRARY_LIMIT: usize = 1_048_576;

/// A text of any length: `head`, `pad` as often as the length needs it, `unit` as
/// often as it fits, and `tail`. It becomes invalid with `wrong` as its tail.
struct Long {
    datatype: &'static str,
    head: &'static str,
    pad: &'static str,
    unit: &'static str,
    tail: &'static str,
    wrong: &'static str,
}

impl Long {
    const fn new(
        datatype: &'static str,
        [head, pad, unit, tail]: [&'static str; 4],
        wrong: &'static str,
    ) -> Self {
        Self {
            datatype,
            head,
            pad,
            unit,
            tail,
            wrong,
        }
    }

    fn text(&self, length: usize, tail: &str) -> String {
        let rest = length - self.head.len() - tail.len();
        let pads = rest % self.unit.len();
        let units = (rest - pads * self.pad.len()) / self.unit.len();
        let text = [
            self.head,
            &self.pad.repeat(pads),
            &self.unit.repeat(units),
            tail,
        ]
        .concat();
        assert_eq!(text.len(), length, "{}", self.datatype);
        text
    }

    fn verify(&self, length: usize) {
        let space = LexicalSpace::xsd(self.datatype).unwrap();
        let datatype = self.datatype;
        assert!(
            space.contains(&self.text(length, self.tail)),
            "{datatype} contains its {length} bytes"
        );
        assert!(
            !space.contains(&self.text(length, self.wrong)),
            "{datatype} doesn't contain its {length} bytes"
        );
    }
}

// bounded: a fixed number of rows for each datatype. hexBinary has its own test,
// because it has no valid text with an odd length.
const LONG: &[Long] = &[
    Long::new("string", ["", "a", "a", ""], "\0"),
    Long::new("anyURI", ["urn:", "a", "a", ""], "\u{ffff}"),
    Long::new("normalizedString", ["", "a", " ", ""], "\t"),
    Long::new("token", ["a", "a", " a", ""], " "),
    Long::new("token", ["a", "a", " a", ""], "  a"),
    Long::new("language", ["en", "a", "-1", ""], "-"),
    Long::new("language", ["en", "a", "-1", ""], "-123456789"),
    Long::new("NMTOKEN", ["", "1", "1", ""], " "),
    Long::new("Name", ["a", "1", "1", ""], "/"),
    Long::new("NCName", ["a", "1", "1", ""], ":"),
    Long::new("base64Binary", ["", "AAAA ", "AAAA", ""], "!"),
    Long::new("base64Binary", ["", "AAAA ", "AAAA", "AA=="], "AB=="),
    Long::new("base64Binary", ["", "AAAA ", "AAAA", "AA A ="], "AA AB="),
    Long::new(
        "dateTime",
        ["2", "0", "0", "-02-29T12:00:00"],
        "-02-30T12:00:00",
    ),
    Long::new(
        "dateTime",
        ["2", "0", "0", "-02-29T12:00:00Z"],
        "1-02-29T12:00:00Z",
    ),
    Long::new("dateTime", ["2000-01-01T24:00:00.", "0", "0", ""], "1"),
    Long::new(
        "dateTimeStamp",
        ["-1", "0", "0", "-01-01T00:00:00Z"],
        "-01-01T00:00:00",
    ),
    Long::new("date", ["1", "9", "9", "96-02-29"], "97-02-29"),
    Long::new("time", ["12:00:00.", "1", "1", "+14:00"], "+14:01"),
    Long::new("gYear", ["1", "2", "2", ""], "x"),
    Long::new("gYearMonth", ["1", "2", "2", "-12"], "-13"),
    Long::new("double", ["", "1", "1", "E1"], "E"),
    Long::new("double", ["1E-", "1", "1", ""], "."),
    Long::new("float", ["-.", "1", "1", ""], "f"),
    Long::new("decimal", ["-1.", "1", "1", ""], "E1"),
    Long::new("integer", ["-", "1", "1", ""], ".0"),
    Long::new(
        "long",
        ["", "0", "0", "9223372036854775807"],
        "9223372036854775808",
    ),
    Long::new("int", ["-", "0", "0", "2147483648"], "2147483649"),
    Long::new("short", ["", "0", "0", "32767"], "32768"),
    Long::new("byte", ["-", "0", "0", "128"], "129"),
    Long::new(
        "unsignedLong",
        ["", "0", "0", "18446744073709551615"],
        "18446744073709551616",
    ),
    Long::new("unsignedInt", ["", "0", "0", "4294967295"], "4294967296"),
    Long::new("unsignedShort", ["", "0", "0", "65535"], "65536"),
    Long::new("unsignedByte", ["", "0", "0", "255"], "256"),
    Long::new("nonNegativeInteger", ["", "1", "1", ""], "x"),
    Long::new("nonPositiveInteger", ["-", "1", "1", ""], "x"),
    Long::new("positiveInteger", ["", "0", "0", "1"], "0"),
    Long::new("negativeInteger", ["-", "0", "0", "1"], "0"),
];

#[test]
fn long_texts_are_judged_around_the_library_limit() {
    for length in [LIBRARY_LIMIT - 1, LIBRARY_LIMIT, LIBRARY_LIMIT + 1] {
        for long in LONG {
            long.verify(length);
        }
        let space = LexicalSpace::HexBinary;
        assert_eq!(space.contains(&"a".repeat(length)), length % 2 == 0);
        assert!(!space.contains(&format!("{}g", "0".repeat(length - 1))));
        assert!(!space.contains(&format!("{} ", "0".repeat(length - 1))));
    }
    assert!(LexicalSpace::HexBinary.contains(&"0F".repeat(LIBRARY_LIMIT / 2 + 1)));
}

#[test]
fn a_wrong_start_makes_a_long_text_invalid() {
    let digits = "1".repeat(LIBRARY_LIMIT);
    let letters = "a".repeat(LIBRARY_LIMIT);
    for (datatype, start, rest) in [
        ("string", "\0", &letters),
        ("token", " ", &letters),
        ("language", "", &letters),
        ("NMTOKEN", " ", &letters),
        ("Name", "", &digits),
        ("NCName", "-", &letters),
        ("NCName", ":", &letters),
        ("base64Binary", " ", &letters),
        ("base64Binary", "AA==", &letters),
        ("gYear", "0", &digits),
        ("dateTime", "", &digits),
        ("double", "--", &digits),
        ("double", "1e1e", &digits),
        ("double", "INF", &digits),
        ("decimal", "1.1.", &digits),
        ("unsignedByte", "-", &digits),
    ] {
        let space = LexicalSpace::xsd(datatype).unwrap();
        assert!(
            !space.contains(&format!("{start}{rest}")),
            "{datatype} {start:?}"
        );
    }
}

#[test]
fn datatypes_without_long_texts_contain_none() {
    for (datatype, text) in [
        ("boolean", "true"),
        ("gMonth", "--12"),
        ("gDay", "---31"),
        ("gMonthDay", "--12-31"),
    ] {
        let space = LexicalSpace::xsd(datatype).unwrap();
        assert!(space.contains(text), "{datatype}");
        for filler in ["0", " "] {
            for length in [LIBRARY_LIMIT - 1, LIBRARY_LIMIT, LIBRARY_LIMIT + 1] {
                let filler = filler.repeat(length - text.len());
                assert!(!space.contains(&format!("{text}{filler}")), "{datatype}");
                assert!(!space.contains(&format!("{filler}{text}")), "{datatype}");
            }
        }
    }
}

/// Calls `judge` with every text of at most `length` characters from `alphabet`.
fn every_text(alphabet: &[char], length: usize, judge: &mut dyn FnMut(&str)) {
    fn extend(text: &mut String, alphabet: &[char], left: usize, judge: &mut dyn FnMut(&str)) {
        judge(text);
        if left > 0 {
            for &character in alphabet {
                text.push(character);
                extend(text, alphabet, left - 1, judge);
                text.pop();
            }
        }
    }
    extend(&mut String::new(), alphabet, length, judge);
}

#[test]
fn the_rules_for_any_length_agree_with_the_library() {
    let strings = |text: &str| {
        for datatype in XsdStringDatatype::ALL {
            assert_eq!(
                LexicalSpace::String(datatype).contains(text),
                datatype.parse_lexical(text).is_ok(),
                "{datatype:?} {text:?}"
            );
        }
        assert_eq!(
            LexicalSpace::AnyUri.contains(text),
            XsdAnyUriValue::parse_lexical(text).is_ok(),
            "anyURI {text:?}"
        );
    };
    for character in '\0'..=char::MAX {
        let mut bytes = [0; 4];
        strings(character.encode_utf8(&mut bytes));
    }
    every_text(&['a', '1', '-', ':', ' ', '\t', '\u{b7}', '\0'], 5, &mut {
        strings
    });
    for length in 7..=10 {
        strings(&"a".repeat(length));
        strings(&format!("a-{}", "1".repeat(length)));
    }
    every_text(&['A', 'B', 'E', 'Q', '/', '=', ' ', '-'], 6, &mut |text| {
        assert_eq!(
            LexicalSpace::Base64Binary.contains(text),
            XsdBase64BinaryValue::parse_lexical(text).is_ok(),
            "base64Binary {text:?}"
        );
    });
    every_text(&['0', '9', 'a', 'F', 'g', ' ', '\u{e9}'], 5, &mut |text| {
        assert_eq!(
            LexicalSpace::HexBinary.contains(text),
            XsdHexBinaryValue::parse_lexical(text).is_ok(),
            "hexBinary {text:?}"
        );
    });
}

#[test]
fn a_shortened_date_is_valid_exactly_when_the_original_is() {
    let years = [
        "0", "2000", "00000", "01234", "10000", "19999", "19996", "20100", "20400", "123",
    ];
    let filler = "0".repeat(70);
    for sign in ["", "-", "--", "+"] {
        for year in years {
            for rest in [
                "",
                "-02-29",
                "-02-29Z",
                "-13",
                "-12",
                "-02-29T24:00:00.",
                "-02-29T24:00:00.1Z",
                "-02-29T12:00:00.x",
                "T00:00:00",
                "-02-29T24:00:00.0.0",
            ] {
                // The library reads these itself; only the length differs.
                for text in [
                    format!("{sign}{year}{filler}{year}{rest}"),
                    format!("{sign}{year}{rest}{filler}"),
                    format!("{sign}{year}{rest}{filler}1-05:00"),
                ] {
                    for datatype in [
                        XsdCalendarDatatype::DateTime,
                        XsdCalendarDatatype::DateTimeStamp,
                        XsdCalendarDatatype::Date,
                        XsdCalendarDatatype::Time,
                        XsdCalendarDatatype::GYear,
                        XsdCalendarDatatype::GYearMonth,
                        XsdCalendarDatatype::GMonthDay,
                    ] {
                        assert_eq!(
                            LexicalSpace::Calendar(datatype).contains(&text),
                            datatype.parse_lexical(&text).is_ok(),
                            "{datatype:?} {text:?}"
                        );
                    }
                }
            }
        }
    }
}
