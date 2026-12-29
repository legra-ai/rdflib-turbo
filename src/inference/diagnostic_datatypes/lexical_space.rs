//! Membership in the lexical space of a datatype, as its standard defines it.
//!
//! dt-not-type is about the standard, not about what Python can read (ADR 0095).
//! RDF applies no whitespace processing: spaces around a number are part of the
//! text, and make it invalid.

use xsd_datatypes::{XsdBooleanValue, XsdCalendarDatatype, XsdNumericDatatype, XsdStringDatatype};

use super::{shortened, text};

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

    /// Whether the text is in this lexical space.
    ///
    /// Any length is judged, in a time that grows with the length only. The datatype
    /// library stops at 1 MiB and computes the value, so it gets numbers and dates
    /// with their digits shortened, and `text` has the rules for the others.
    pub(super) fn contains(self, lexical: &str) -> bool {
        match self {
            Self::Numeric(datatype) => shortened::number(datatype, lexical)
                .is_some_and(|short| datatype.borrow_lexical(&short).is_ok()),
            Self::Calendar(datatype) => shortened::calendar(lexical)
                .is_some_and(|short| datatype.parse_lexical(&short).is_ok()),
            Self::String(datatype) => text::string(datatype, lexical),
            // No valid text is long.
            Self::Boolean => XsdBooleanValue::parse_lexical(lexical).is_ok(),
            Self::HexBinary => text::hex_binary(lexical),
            Self::Base64Binary => text::base64_binary(lexical),
            Self::AnyUri => text::characters(lexical),
            Self::XmlLiteral => text::xml_content(lexical),
            Self::PlainLiteral => text::plain(lexical),
        }
    }
}

#[cfg(test)]
#[path = "lexical_space_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "long_text_tests.rs"]
mod long_text_tests;
