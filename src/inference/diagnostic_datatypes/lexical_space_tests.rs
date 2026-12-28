//! The limits of each lexical space. The expected answers come from XML Schema 1.1
//! part 2, RDF 1.1 Concepts and rdf:PlainLiteral, never from a product.

use super::LexicalSpace;

struct Limits {
    datatype: &'static str,
    valid: &'static [&'static str],
    invalid: &'static [&'static str],
}

/// Texts that are no number in any of the integer datatypes.
const NO_INTEGER: &[&str] = &[
    "", " 1", "1 ", "1\n", "+", "-", "--1", "+-1", "1.0", "1.", "1e2", "1_0", "0x1", "\u{661}",
    "\u{ff11}", "INF", "NaN", "one",
];

// bounded: one fixed row for each datatype.
const XSD: &[Limits] = &[
    // 3.3.1, 3.4.1, 3.4.2: characters of XML; no tabs or line ends; no loose spaces.
    Limits {
        datatype: "string",
        valid: &["", " ", "a\tb\r\nc", "\u{1}", "\u{10ffff}"],
        invalid: &["\0", "\u{fffe}", "\u{ffff}"],
    },
    Limits {
        datatype: "normalizedString",
        valid: &["", " ", " a  b ", "\u{a0}"],
        invalid: &["a\tb", "a\nb", "a\rb", "\0"],
    },
    Limits {
        datatype: "token",
        valid: &["", "a", "a b", "\u{a0}a"],
        invalid: &[" ", " a", "a ", "a  b", "a\tb", "a\nb"],
    },
    // 3.4.3 to 3.4.7
    Limits {
        datatype: "language",
        valid: &["a", "en", "en-US", "abcdefgh", "abcdefgh-12345678", "x-1"],
        invalid: &[
            "",
            "abcdefghi",
            "en-",
            "-en",
            "en-123456789",
            "1",
            "e1",
            "en_US",
            "en US",
        ],
    },
    Limits {
        datatype: "NMTOKEN",
        valid: &["a", "1a", "-", ".", ":", "a:b", "\u{b7}", "\u{4e2d}"],
        invalid: &["", " a", "a b", "a/b", "a@b", "\u{b2}"],
    },
    Limits {
        datatype: "Name",
        valid: &["a", "_", ":", "a:b:c", "a-1.\u{b7}", "\u{e9}"],
        invalid: &["", "1a", "-a", ".a", "\u{b7}a", "a b"],
    },
    Limits {
        datatype: "NCName",
        valid: &["a", "_", "a-1.\u{b7}", "\u{e9}"],
        invalid: &["", ":", "a:b", "1a", "-a", ".a", "a b"],
    },
    // 3.3.2: no capitals.
    Limits {
        datatype: "boolean",
        valid: &["true", "false", "0", "1"],
        invalid: &["", "TRUE", "True", "yes", "2", "01", " 1", "true "],
    },
    // 3.3.3: no exponent, no infinity.
    Limits {
        datatype: "decimal",
        valid: &["0", "-0", "+1", "1.", ".5", "-.5", "007.500", "1.0"],
        invalid: &[
            "", ".", "+", "-.", "1e2", "1E2", "INF", "NaN", "1_0", " 1", "1 ", "1.2.3", "1,0",
        ],
    },
    // 3.3.4, 3.3.5: any size of number is in the lexical space.
    Limits {
        datatype: "float",
        valid: &[
            "0",
            "-0",
            "0.0E0",
            "3.4028235E38",
            "3.5E38",
            "1E99999",
            "1.4E-45",
            "1E-99999",
            "INF",
            "+INF",
            "-INF",
            "NaN",
            ".5",
            "5.",
            "1e+2",
        ],
        invalid: &[
            "", ".", "e1", "1e", "1e1.5", "inf", "Infinity", "nan", "-NaN", "+NaN", "1_0", " 1",
            "1 ", "0x1p3", "1f",
        ],
    },
    Limits {
        datatype: "double",
        valid: &[
            "0",
            "-0.0",
            "1.7976931348623157E308",
            "1.8E308",
            "1E99999",
            "4.9E-324",
            "1E-99999",
            "INF",
            "+INF",
            "-INF",
            "NaN",
            ".5",
            "5.",
            "1e-2",
        ],
        invalid: &[
            "", ".", "e1", "1e", "1e1.5", "inf", "Infinity", "nan", "-NaN", "+NaN", "1_0", " 1",
            "1 ", "0x1p3", "1d",
        ],
    },
    // 3.4.13 to 3.4.25: the first and last value, and one beyond.
    Limits {
        datatype: "integer",
        valid: &[
            "0",
            "-0",
            "+0",
            "007",
            "99999999999999999999999999999999999999999999999999",
        ],
        invalid: &["99999999999999999999999999999999999999999999999999x"],
    },
    Limits {
        datatype: "long",
        valid: &["-9223372036854775808", "9223372036854775807"],
        invalid: &["-9223372036854775809", "9223372036854775808"],
    },
    Limits {
        datatype: "int",
        valid: &["-2147483648", "2147483647"],
        invalid: &["-2147483649", "2147483648"],
    },
    Limits {
        datatype: "short",
        valid: &["-32768", "32767"],
        invalid: &["-32769", "32768"],
    },
    Limits {
        datatype: "byte",
        valid: &[
            "-128",
            "127",
            "+127",
            "-0",
            "0000000000000000000000000000000000000000000000000000127",
        ],
        invalid: &[
            "-129",
            "128",
            "0000000000000000000000000000000000000000000000000000128",
        ],
    },
    Limits {
        datatype: "unsignedLong",
        valid: &["0", "-0", "18446744073709551615"],
        invalid: &["-1", "18446744073709551616"],
    },
    Limits {
        datatype: "unsignedInt",
        valid: &["0", "-0", "4294967295"],
        invalid: &["-1", "4294967296"],
    },
    Limits {
        datatype: "unsignedShort",
        valid: &["0", "-0", "65535"],
        invalid: &["-1", "65536"],
    },
    Limits {
        datatype: "unsignedByte",
        valid: &["0", "-0", "255"],
        invalid: &["-1", "256"],
    },
    Limits {
        datatype: "nonNegativeInteger",
        valid: &[
            "0",
            "-0",
            "99999999999999999999999999999999999999999999999999",
        ],
        invalid: &["-1", "-99999999999999999999999999999999999999999999999999"],
    },
    Limits {
        datatype: "positiveInteger",
        valid: &[
            "1",
            "+1",
            "99999999999999999999999999999999999999999999999999",
        ],
        invalid: &[
            "0",
            "-0",
            "-1",
            "00000000000000000000000000000000000000000000000000",
        ],
    },
    Limits {
        datatype: "nonPositiveInteger",
        valid: &[
            "0",
            "+0",
            "-1",
            "-99999999999999999999999999999999999999999999999999",
        ],
        invalid: &["1", "99999999999999999999999999999999999999999999999999"],
    },
    Limits {
        datatype: "negativeInteger",
        valid: &["-1", "-99999999999999999999999999999999999999999999999999"],
        invalid: &[
            "0",
            "-0",
            "1",
            "-00000000000000000000000000000000000000000000000000",
        ],
    },
    // 3.3.7, 3.4.28: 24:00:00 ends a day; zones up to 14 hours; years beyond 9999.
    Limits {
        datatype: "dateTime",
        valid: &[
            "2026-01-01T00:00:00",
            "2026-12-31T23:59:59.999999999",
            "2026-01-01T24:00:00",
            "2026-01-01T24:00:00.00",
            "2024-02-29T00:00:00Z",
            "2026-01-01T00:00:00+14:00",
            "2026-01-01T00:00:00-14:00",
            "0000-01-01T00:00:00",
            "-0001-01-01T00:00:00",
            "12026-01-01T00:00:00",
        ],
        invalid: &[
            "",
            "2026-01-01",
            "2026-01-01T",
            "2026-01-01 00:00:00",
            "2026-01-01t00:00:00",
            "2026-01-01T24:00:01",
            "2026-01-01T24:00:00.1",
            "2026-01-01T25:00:00",
            "2026-01-01T00:60:00",
            "2026-01-01T00:00:60",
            "2026-01-01T00:00:00.",
            "2026-01-01T00:00:00.5junk",
            "2026-02-29T00:00:00",
            "2026-13-01T00:00:00",
            "2026-1-1T00:00:00",
            "2026-01-01T0:00:00",
            "2026-01-01T00:00:00z",
            "2026-01-01T00:00:00+14:01",
            "2026-01-01T00:00:00+15:00",
            "2026-01-01T00:00:00+1:00",
            "026-01-01T00:00:00",
            "02026-01-01T00:00:00",
            "+2026-01-01T00:00:00",
            " 2026-01-01T00:00:00",
            "2026-01-01T00:00:00 ",
        ],
    },
    Limits {
        datatype: "dateTimeStamp",
        valid: &["2026-01-01T00:00:00Z", "2026-01-01T24:00:00-05:00"],
        invalid: &["", "2026-01-01T00:00:00"],
    },
    // 3.3.8, 3.3.9
    Limits {
        datatype: "time",
        valid: &[
            "00:00:00",
            "23:59:59.999999999",
            "24:00:00",
            "00:00:00Z",
            "00:00:00-14:00",
        ],
        invalid: &[
            "",
            "24:00:01",
            "0:00:00",
            "00:00",
            "00:00:60",
            "00:00:00.",
            "00:00:00.5junk",
            "00:00:00+14:01",
            " 00:00:00",
        ],
    },
    Limits {
        datatype: "date",
        valid: &[
            "2026-01-01",
            "2024-02-29",
            "2000-02-29",
            "2026-12-31Z",
            "2026-01-01-14:00",
            "-0001-01-01",
            "12026-01-01",
        ],
        invalid: &[
            "",
            "2026-02-29",
            "1900-02-29",
            "2026-04-31",
            "2026-00-01",
            "2026-01-00",
            "2026-1-1",
            "2026-01-01T00:00:00",
            "2026-01-01+14:01",
            "26-01-01",
        ],
    },
    // 3.3.10 to 3.3.14
    Limits {
        datatype: "gYear",
        valid: &["0000", "9999", "10000", "-0001", "2026Z"],
        invalid: &["", "999", "02026", "2026-01", "+2026"],
    },
    Limits {
        datatype: "gYearMonth",
        valid: &["2026-01", "2026-12Z"],
        invalid: &["", "2026-00", "2026-13", "2026-1", "2026"],
    },
    Limits {
        datatype: "gMonth",
        valid: &["--01", "--12", "--01Z"],
        invalid: &["", "--00", "--13", "1", "01", "--1"],
    },
    Limits {
        datatype: "gDay",
        valid: &["---01", "---31", "---01Z"],
        invalid: &["", "---00", "---32", "1", "01"],
    },
    Limits {
        datatype: "gMonthDay",
        valid: &["--02-29", "--12-31", "--01-01Z"],
        invalid: &["", "--02-30", "--04-31", "02-28", "--13-01"],
    },
    // 3.3.15, 3.3.16: whole bytes.
    Limits {
        datatype: "hexBinary",
        valid: &["", "00", "0fA9"],
        invalid: &[
            "0",
            "abc",
            "0g",
            "0x00",
            " 00",
            "00 ",
            "0 0",
            "\u{661}\u{661}",
        ],
    },
    Limits {
        datatype: "base64Binary",
        valid: &["", "QQ==", "QUI=", "QUJD", "QUJDRA==", "Q U J D", "+/+/"],
        invalid: &[
            "Q", "QQ", "QQ=", "QQ===", "====", "Q===", "QR==", "QUJ=", "QUJD=", "QUJ-", " QUJD",
            "QUJD ",
        ],
    },
    // 3.3.17: any characters of XML; the syntax of an IRI is a separate matter.
    Limits {
        datatype: "anyURI",
        valid: &[
            "",
            "http://example.org/a",
            "a b",
            "%zz",
            "http://[x",
            "\u{e9}",
        ],
        invalid: &["\0", "\u{ffff}"],
    },
];

// bounded: one fixed row for each datatype.
const RDF: &[Limits] = &[
    Limits {
        datatype: "XMLLiteral",
        valid: &[
            "",
            "hello",
            " a <b>x</b> c ",
            "<a/><b/>",
            "<a xmlns='urn:a'/>",
            "<!--c-->",
            "<?p i?>",
            "&amp;&#65;",
            "<![CDATA[<]]>",
            "<x></x>",
            "<a xmlns:p='urn:p'><p:b/></a>",
        ],
        invalid: &[
            "<a>",
            "</a>",
            "<",
            "&",
            "&unknown;",
            "&#0;",
            "<a></b>",
            "<p:a/>",
            "<a b='1' b='2'/>",
            "<a b=1/>",
            "</x><x>",
            "</x><!--",
            "]]>",
            "<!DOCTYPE a><a/>",
            "<?xml version='1.0'?><a/>",
            "<a xmlns:p=''/>",
        ],
    },
    Limits {
        datatype: "PlainLiteral",
        valid: &["@", "a@", "a@en", "a@b@en-US", "two\nlines@en"],
        invalid: &["", "a", "a@-", "a@en-", "a@e n"],
    },
];

fn verify(limits: &Limits, space: Option<LexicalSpace>) {
    let datatype = limits.datatype;
    let space = space.unwrap_or_else(|| panic!("{datatype} is not checked"));
    for text in limits.valid {
        assert!(space.contains(text), "{datatype} contains {text:?}");
    }
    for text in limits.invalid {
        assert!(!space.contains(text), "{datatype} doesn't contain {text:?}");
    }
}

#[test]
fn xsd_datatypes_contain_their_limits_and_nothing_beyond() {
    for limits in XSD {
        verify(limits, LexicalSpace::xsd(limits.datatype));
    }
}

#[test]
fn rdf_datatypes_contain_their_limits_and_nothing_beyond() {
    for limits in RDF {
        verify(limits, LexicalSpace::rdf(limits.datatype));
    }
}

#[test]
fn integers_are_ascii_digits_with_at_most_a_sign() {
    for name in [
        "integer",
        "long",
        "int",
        "short",
        "byte",
        "unsignedLong",
        "unsignedInt",
        "unsignedShort",
        "unsignedByte",
        "nonNegativeInteger",
        "positiveInteger",
        "nonPositiveInteger",
        "negativeInteger",
    ] {
        let space = LexicalSpace::xsd(name).unwrap();
        for text in NO_INTEGER {
            assert!(!space.contains(text), "{name} doesn't contain {text:?}");
        }
    }
}

#[test]
fn a_million_digits_are_judged_without_computing_the_number() {
    let started = std::time::Instant::now();
    for (name, text, valid) in [
        ("integer", format!("1{}", "0".repeat(1_000_000)), true),
        ("decimal", format!("0.{}1", "0".repeat(1_000_000)), true),
        ("decimal", format!("0.{}1.", "0".repeat(1_000_000)), false),
        ("byte", format!("{}127", "0".repeat(1_000_000)), true),
        ("byte", "9".repeat(1_000_000), false),
        ("integer", format!("{}x", "0".repeat(1_000_000)), false),
    ] {
        assert_eq!(
            LexicalSpace::xsd(name).unwrap().contains(&text),
            valid,
            "{name}"
        );
    }
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

#[test]
fn a_text_beyond_the_library_limit_is_not_called_invalid() {
    let long = "a b ".repeat(300_000);
    for name in ["string", "token", "base64Binary"] {
        assert!(LexicalSpace::xsd(name).unwrap().contains(&long), "{name}");
    }
}

#[test]
fn other_datatypes_are_not_checked() {
    for name in ["XMLLiteral", "PlainLiteral", "HTML", "unknown", ""] {
        assert_eq!(LexicalSpace::xsd(name), None);
    }
    for name in ["integer", "HTML", "langString"] {
        assert_eq!(LexicalSpace::rdf(name), None);
    }
}
