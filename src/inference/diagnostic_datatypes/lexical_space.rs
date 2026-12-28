//! Membership in the lexical space of a datatype, as its standard defines it.
//!
//! dt-not-type is about the standard, not about what Python can read (ADR 0095).
//! RDF applies no whitespace processing: spaces around a number are part of the
//! text, and make it invalid.

use xsd_datatypes::{
    NumericInterpretationError, NumericLexicalError, XsdAnyUriError, XsdAnyUriValue,
    XsdBase64BinaryValue, XsdBinaryError, XsdBooleanError, XsdBooleanValue, XsdCalendarDatatype,
    XsdCalendarError, XsdHexBinaryValue, XsdNumericDatatype, XsdStringDatatype, XsdStringError,
};

use super::text;

/// A datatype whose lexical space is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LexicalSpace {
    Numeric(XsdNumericDatatype),
    String(XsdStringDatatype),
    Calendar(XsdCalendarDatatype),
    Boolean,
    HexBinary,
    Base64Binary,
    AnyUri,
    XmlLiteral,
    PlainLiteral,
}

impl LexicalSpace {
    /// The checked datatype with this name in the XML Schema namespace.
    pub(super) fn xsd(name: &str) -> Option<Self> {
        use XsdCalendarDatatype as Calendar;
        use XsdNumericDatatype as Numeric;
        use XsdStringDatatype as Text;
        Some(match name {
            "string" => Self::String(Text::String),
            "integer" => Self::Numeric(Numeric::Integer),
            "decimal" => Self::Numeric(Numeric::Decimal),
            "double" => Self::Numeric(Numeric::Double),
            "float" => Self::Numeric(Numeric::Float),
            "boolean" => Self::Boolean,
            "dateTime" => Self::Calendar(Calendar::DateTime),
            "date" => Self::Calendar(Calendar::Date),
            "time" => Self::Calendar(Calendar::Time),
            "dateTimeStamp" => Self::Calendar(Calendar::DateTimeStamp),
            "long" => Self::Numeric(Numeric::Long),
            "int" => Self::Numeric(Numeric::Int),
            "short" => Self::Numeric(Numeric::Short),
            "byte" => Self::Numeric(Numeric::Byte),
            "unsignedLong" => Self::Numeric(Numeric::UnsignedLong),
            "unsignedInt" => Self::Numeric(Numeric::UnsignedInt),
            "unsignedShort" => Self::Numeric(Numeric::UnsignedShort),
            "unsignedByte" => Self::Numeric(Numeric::UnsignedByte),
            "nonNegativeInteger" => Self::Numeric(Numeric::NonNegativeInteger),
            "nonPositiveInteger" => Self::Numeric(Numeric::NonPositiveInteger),
            "positiveInteger" => Self::Numeric(Numeric::PositiveInteger),
            "negativeInteger" => Self::Numeric(Numeric::NegativeInteger),
            "anyURI" => Self::AnyUri,
            "hexBinary" => Self::HexBinary,
            "base64Binary" => Self::Base64Binary,
            "normalizedString" => Self::String(Text::NormalizedString),
            "token" => Self::String(Text::Token),
            "language" => Self::String(Text::Language),
            "Name" => Self::String(Text::Name),
            "NCName" => Self::String(Text::NcName),
            "NMTOKEN" => Self::String(Text::NmToken),
            "gYear" => Self::Calendar(Calendar::GYear),
            "gYearMonth" => Self::Calendar(Calendar::GYearMonth),
            "gMonth" => Self::Calendar(Calendar::GMonth),
            "gDay" => Self::Calendar(Calendar::GDay),
            "gMonthDay" => Self::Calendar(Calendar::GMonthDay),
            _ => return None,
        })
    }

    /// The checked datatype with this name in the RDF namespace.
    pub(super) fn rdf(name: &str) -> Option<Self> {
        match name {
            "XMLLiteral" => Some(Self::XmlLiteral),
            "PlainLiteral" => Some(Self::PlainLiteral),
            _ => None,
        }
    }

    /// Whether the text is in this lexical space. A text beyond the size that the
    /// datatype library reads (1 MiB) isn't judged, so it isn't called invalid.
    pub(super) fn contains(self, lexical: &str) -> bool {
        match self {
            Self::Numeric(datatype) => numeric(datatype, lexical),
            Self::String(datatype) => !matches!(
                datatype.borrow_lexical(lexical),
                Err(XsdStringError::InvalidLexical)
            ),
            Self::Calendar(datatype) => !matches!(
                datatype.parse_lexical(lexical),
                Err(XsdCalendarError::InvalidLexical)
            ),
            Self::Boolean => !matches!(
                XsdBooleanValue::parse_lexical(lexical),
                Err(XsdBooleanError::InvalidLexical)
            ),
            Self::HexBinary => !matches!(
                XsdHexBinaryValue::parse_lexical(lexical),
                Err(XsdBinaryError::InvalidLexical)
            ),
            Self::Base64Binary => !matches!(
                XsdBase64BinaryValue::parse_lexical(lexical),
                Err(XsdBinaryError::InvalidLexical)
            ),
            Self::AnyUri => !matches!(
                XsdAnyUriValue::parse_lexical(lexical),
                Err(XsdAnyUriError::InvalidLexical)
            ),
            Self::XmlLiteral => text::xml_content(lexical),
            Self::PlainLiteral => text::plain(lexical),
        }
    }
}

/// Digits that decide every range of the integer datatypes; the largest has 20.
const DECISIVE_DIGITS: usize = 40;

fn numeric(datatype: XsdNumericDatatype, lexical: &str) -> bool {
    use XsdNumericDatatype::{Decimal, Double, Float};
    // The library computes the exact value, which takes a minute for a million
    // digits. The digits after the decisive ones only have to be digits.
    if lexical.len() <= DECISIVE_DIGITS || matches!(datatype, Double | Float) {
        return interprets(datatype, lexical);
    }
    let unsigned = lexical.strip_prefix(['+', '-']).unwrap_or(lexical);
    let sign = &lexical[..lexical.len() - unsigned.len()];
    let (whole, fraction) = match datatype {
        Decimal => unsigned.split_once('.').unwrap_or((unsigned, "")),
        _ => (unsigned, ""),
    };
    if ![whole, fraction]
        .iter()
        .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return false;
    }
    let significant = whole.trim_start_matches('0');
    let decisive = &significant[..significant.len().min(DECISIVE_DIGITS)];
    interprets(datatype, &format!("{sign}0{decisive}"))
}

fn interprets(datatype: XsdNumericDatatype, lexical: &str) -> bool {
    !matches!(
        datatype.borrow_lexical(lexical),
        Err(NumericInterpretationError::Lexical(
            NumericLexicalError::InvalidLexicalForm | NumericLexicalError::OutOfRange
        ))
    )
}

#[cfg(test)]
#[path = "lexical_space_tests.rs"]
mod tests;
