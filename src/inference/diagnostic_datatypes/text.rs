//! Lexical spaces of the datatypes that hold text or octets, for texts of any length.

use oxilangtag::LanguageTag;
use xsd_datatypes::{Xml11Characters, Xml11Name, XsdStringDatatype};

/// xsd:string and xsd:anyURI: characters of XML 1.1.
pub(super) fn characters(text: &str) -> bool {
    Xml11Characters::validate(text).is_ok()
}

/// xsd:string and the datatypes below it (XML Schema 1.1 part 2, 3.3.1 and 3.4.1 to 3.4.7).
pub(super) fn string(datatype: XsdStringDatatype, text: &str) -> bool {
    match datatype {
        XsdStringDatatype::String => characters(text),
        XsdStringDatatype::NormalizedString => normalized(text),
        XsdStringDatatype::Token => {
            normalized(text)
                && !text.starts_with(' ')
                && !text.ends_with(' ')
                && !text.contains("  ")
        }
        XsdStringDatatype::Language => language(text),
        XsdStringDatatype::Name => {
            text.starts_with(|c| c == ':' || Xml11Name::name_start(c)) && name_characters(text)
        }
        XsdStringDatatype::NcName => Xml11Name::ncname(text),
        XsdStringDatatype::NmToken => !text.is_empty() && name_characters(text),
    }
}

fn normalized(text: &str) -> bool {
    characters(text) && !text.contains(['\t', '\r', '\n'])
}

fn name_characters(text: &str) -> bool {
    text.chars().all(|c| c == ':' || Xml11Name::name_char(c))
}

/// `[a-zA-Z]{1,8}(-[a-zA-Z0-9]{1,8})*`
fn language(text: &str) -> bool {
    text.split('-').enumerate().all(|(position, part)| {
        (1..=8).contains(&part.len())
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphabetic() || (position > 0 && byte.is_ascii_digit()))
    })
}

/// xsd:hexBinary (3.3.15): pairs of hexadecimal digits.
pub(super) fn hex_binary(text: &str) -> bool {
    text.len().is_multiple_of(2) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// xsd:base64Binary (3.3.16): groups of four digits with at most one space between
/// two characters. The last group can end in `=` or `==`, and the digit before that
/// has no bits that would get lost.
pub(super) fn base64_binary(text: &str) -> bool {
    let mut digits = 0_usize;
    let mut padding = 0_usize;
    let mut last = b'A';
    let mut previous = None;
    for byte in text.bytes() {
        match byte {
            b' ' if matches!(previous, None | Some(b' ')) => return false,
            b' ' => {}
            b'=' => padding += 1,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' if padding == 0 => {
                digits += 1;
                last = byte;
            }
            _ => return false,
        }
        previous = Some(byte);
    }
    previous != Some(b' ')
        && match (digits % 4, padding) {
            (0, 0) => true,
            (3, 1) => b"AEIMQUYcgkosw048".contains(&last),
            (2, 2) => b"AQgw".contains(&last),
            _ => false,
        }
}

/// rdf:PlainLiteral: the last `@` starts a language tag, which can be empty.
pub(super) fn plain(text: &str) -> bool {
    text.rsplit_once('@')
        .is_some_and(|(_, tag)| tag.is_empty() || LanguageTag::parse(tag).is_ok())
}

/// rdf:XMLLiteral (RDF 1.1 Concepts, section 5.2): text that becomes a well-formed
/// XML document with namespaces between a start tag and an end tag.
pub(super) fn xml_content(text: &str) -> bool {
    // bounded: one scalar lexical value.
    let embedded = format!("<x>{text}</x>");
    let Ok(document) = roxmltree::Document::parse(&embedded) else {
        return false;
    };
    // The content can't end the surrounding element and start another one.
    document.root_element().range() == (0..embedded.len())
        // Namespaces 1.0: only the default prefix can be undeclared.
        && document.descendants().all(|node| {
            node.namespaces()
                .all(|ns| ns.name().is_none() || !ns.uri().is_empty())
        })
}
