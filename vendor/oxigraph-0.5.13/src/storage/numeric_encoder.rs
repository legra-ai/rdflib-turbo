#![allow(clippy::unreadable_literal)]

use crate::model::*;
pub use super::encoded_graph_name::EncodedGraphName;
use crate::storage::error::{CorruptionError, StorageError};
use crate::storage::small_string::SmallString;
#[cfg(feature = "rdf-12")]
use crate::storage::spelling::SpelledTerms;
use crate::storage::spelling::{LongLanguage, SmallLanguage, lower_case};
#[cfg(feature = "rdf-12")]
use crate::storage::spelling::TripleId;
use oxsdatatypes::*;
use siphasher::sip128::Hasher128;
#[cfg(feature = "exact-term-storage")]
use siphasher::sip128::SipHasher13 as StringHasher;
#[cfg(not(feature = "exact-term-storage"))]
use siphasher::sip128::SipHasher24 as StringHasher;
use std::fmt::Debug;
use std::hash::{Hash, Hasher};
use std::mem::discriminant;
use std::str;

#[derive(Eq, PartialEq, Debug, Clone, Copy)]
pub struct StrHash {
    hash: [u8; 16],
}

impl StrHash {
    pub fn new(value: &str) -> Self {
        let mut hasher = StringHasher::new();
        hasher.write(value.as_bytes());
        Self {
            hash: u128::from(hasher.finish128()).to_be_bytes(),
        }
    }

    #[inline]
    pub fn from_be_bytes(hash: [u8; 16]) -> Self {
        Self { hash }
    }

    #[inline]
    pub fn to_be_bytes(self) -> [u8; 16] {
        self.hash
    }
}

impl Hash for StrHash {
    #[inline]
    #[expect(clippy::host_endian_bytes)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u128(u128::from_ne_bytes(self.hash))
    }
}

#[derive(Debug, Clone)]
pub enum EncodedTerm {
    DefaultGraph, // TODO: do we still need it?
    NamedNode {
        iri_id: StrHash,
    },
    NumericalBlankNode {
        id: [u8; 16],
    },
    SmallBlankNode(SmallString),
    BigBlankNode {
        id_id: StrHash,
    },
    SmallStringLiteral(SmallString),
    BigStringLiteral {
        value_id: StrHash,
    },
    SmallSmallLangStringLiteral {
        value: SmallString,
        language: SmallLanguage,
    },
    SmallBigLangStringLiteral {
        value: SmallString,
        language_id: LongLanguage,
    },
    BigSmallLangStringLiteral {
        value_id: StrHash,
        language: SmallLanguage,
    },
    BigBigLangStringLiteral {
        value_id: StrHash,
        language_id: LongLanguage,
    },
    #[cfg(feature = "rdf-12")]
    LtrSmallSmallDirLangStringLiteral {
        value: SmallString,
        language: SmallLanguage,
    },
    #[cfg(feature = "rdf-12")]
    LtrSmallBigDirLangStringLiteral {
        value: SmallString,
        language_id: LongLanguage,
    },
    #[cfg(feature = "rdf-12")]
    LtrBigSmallDirLangStringLiteral {
        value_id: StrHash,
        language: SmallLanguage,
    },
    #[cfg(feature = "rdf-12")]
    LtrBigBigDirLangStringLiteral {
        value_id: StrHash,
        language_id: LongLanguage,
    },
    #[cfg(feature = "rdf-12")]
    RtlSmallSmallDirLangStringLiteral {
        value: SmallString,
        language: SmallLanguage,
    },
    #[cfg(feature = "rdf-12")]
    RtlSmallBigDirLangStringLiteral {
        value: SmallString,
        language_id: LongLanguage,
    },
    #[cfg(feature = "rdf-12")]
    RtlBigSmallDirLangStringLiteral {
        value_id: StrHash,
        language: SmallLanguage,
    },
    #[cfg(feature = "rdf-12")]
    RtlBigBigDirLangStringLiteral {
        value_id: StrHash,
        language_id: LongLanguage,
    },
    SmallTypedLiteral {
        value: SmallString,
        datatype_id: StrHash,
    },
    BigTypedLiteral {
        value_id: StrHash,
        datatype_id: StrHash,
    },
    BooleanLiteral(Boolean),
    FloatLiteral(Float),
    DoubleLiteral(Double),
    IntegerLiteral(Integer),
    DecimalLiteral(Decimal),
    DateTimeLiteral(DateTime),
    TimeLiteral(Time),
    DateLiteral(Date),
    GYearMonthLiteral(GYearMonth),
    GYearLiteral(GYear),
    GMonthDayLiteral(GMonthDay),
    GDayLiteral(GDay),
    GMonthLiteral(GMonth),
    DurationLiteral(Duration),
    YearMonthDurationLiteral(YearMonthDuration),
    DayTimeDurationLiteral(DayTimeDuration),
    #[cfg(feature = "rdf-12")]
    /// TURBO-PATCH: an interned triple term, keyed like a string (see `EncodedTriple::key`).
    Triple(TripleId),
}

impl PartialEq for EncodedTerm {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        // TURBO-PATCH: graph-name and IRI comparisons dominate scans; decide
        // them before the full variant match, which `rdf-12` makes larger.
        if let (Self::NamedNode { iri_id: a }, Self::NamedNode { iri_id: b }) = (self, other) {
            return a == b;
        }
        discriminant(self) == discriminant(other)
            && match (self, other) {
                (Self::DefaultGraph, Self::DefaultGraph) => true,
                (Self::NamedNode { iri_id: iri_id_a }, Self::NamedNode { iri_id: iri_id_b }) => {
                    iri_id_a == iri_id_b
                }
                (Self::NumericalBlankNode { id: id_a }, Self::NumericalBlankNode { id: id_b }) => {
                    id_a == id_b
                }
                (Self::SmallBlankNode(id_a), Self::SmallBlankNode(id_b)) => id_a == id_b,
                (Self::BigBlankNode { id_id: id_a }, Self::BigBlankNode { id_id: id_b }) => {
                    id_a == id_b
                }
                (Self::SmallStringLiteral(a), Self::SmallStringLiteral(b)) => a == b,
                (
                    Self::BigStringLiteral {
                        value_id: value_id_a,
                    },
                    Self::BigStringLiteral {
                        value_id: value_id_b,
                    },
                ) => value_id_a == value_id_b,
                (
                    Self::SmallSmallLangStringLiteral {
                        value: value_a,
                        language: language_a,
                    },
                    Self::SmallSmallLangStringLiteral {
                        value: value_b,
                        language: language_b,
                    },
                ) => value_a == value_b && language_a == language_b,
                (
                    Self::SmallBigLangStringLiteral {
                        value: value_a,
                        language_id: language_id_a,
                    },
                    Self::SmallBigLangStringLiteral {
                        value: value_b,
                        language_id: language_id_b,
                    },
                ) => value_a == value_b && language_id_a == language_id_b,
                (
                    Self::BigSmallLangStringLiteral {
                        value_id: value_id_a,
                        language: language_a,
                    },
                    Self::BigSmallLangStringLiteral {
                        value_id: value_id_b,
                        language: language_b,
                    },
                ) => value_id_a == value_id_b && language_a == language_b,
                (
                    Self::BigBigLangStringLiteral {
                        value_id: value_id_a,
                        language_id: language_id_a,
                    },
                    Self::BigBigLangStringLiteral {
                        value_id: value_id_b,
                        language_id: language_id_b,
                    },
                ) => value_id_a == value_id_b && language_id_a == language_id_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::LtrSmallSmallDirLangStringLiteral {
                        value: value_a,
                        language: language_a,
                    },
                    Self::LtrSmallSmallDirLangStringLiteral {
                        value: value_b,
                        language: language_b,
                    },
                ) => value_a == value_b && language_a == language_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::LtrSmallBigDirLangStringLiteral {
                        value: value_a,
                        language_id: language_id_a,
                    },
                    Self::LtrSmallBigDirLangStringLiteral {
                        value: value_b,
                        language_id: language_id_b,
                    },
                ) => value_a == value_b && language_id_a == language_id_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::LtrBigSmallDirLangStringLiteral {
                        value_id: value_id_a,
                        language: language_a,
                    },
                    Self::LtrBigSmallDirLangStringLiteral {
                        value_id: value_id_b,
                        language: language_b,
                    },
                ) => value_id_a == value_id_b && language_a == language_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::LtrBigBigDirLangStringLiteral {
                        value_id: value_id_a,
                        language_id: language_id_a,
                    },
                    Self::LtrBigBigDirLangStringLiteral {
                        value_id: value_id_b,
                        language_id: language_id_b,
                    },
                ) => value_id_a == value_id_b && language_id_a == language_id_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::RtlSmallSmallDirLangStringLiteral {
                        value: value_a,
                        language: language_a,
                    },
                    Self::RtlSmallSmallDirLangStringLiteral {
                        value: value_b,
                        language: language_b,
                    },
                ) => value_a == value_b && language_a == language_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::RtlSmallBigDirLangStringLiteral {
                        value: value_a,
                        language_id: language_id_a,
                    },
                    Self::RtlSmallBigDirLangStringLiteral {
                        value: value_b,
                        language_id: language_id_b,
                    },
                ) => value_a == value_b && language_id_a == language_id_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::RtlBigSmallDirLangStringLiteral {
                        value_id: value_id_a,
                        language: language_a,
                    },
                    Self::RtlBigSmallDirLangStringLiteral {
                        value_id: value_id_b,
                        language: language_b,
                    },
                ) => value_id_a == value_id_b && language_a == language_b,
                #[cfg(feature = "rdf-12")]
                (
                    Self::RtlBigBigDirLangStringLiteral {
                        value_id: value_id_a,
                        language_id: language_id_a,
                    },
                    Self::RtlBigBigDirLangStringLiteral {
                        value_id: value_id_b,
                        language_id: language_id_b,
                    },
                ) => value_id_a == value_id_b && language_id_a == language_id_b,
                (
                    Self::SmallTypedLiteral {
                        value: value_a,
                        datatype_id: datatype_id_a,
                    },
                    Self::SmallTypedLiteral {
                        value: value_b,
                        datatype_id: datatype_id_b,
                    },
                ) => value_a == value_b && datatype_id_a == datatype_id_b,
                (
                    Self::BigTypedLiteral {
                        value_id: value_id_a,
                        datatype_id: datatype_id_a,
                    },
                    Self::BigTypedLiteral {
                        value_id: value_id_b,
                        datatype_id: datatype_id_b,
                    },
                ) => value_id_a == value_id_b && datatype_id_a == datatype_id_b,
                (Self::BooleanLiteral(a), Self::BooleanLiteral(b)) => a == b,
                (Self::FloatLiteral(a), Self::FloatLiteral(b)) => a.is_identical_with(*b),
                (Self::DoubleLiteral(a), Self::DoubleLiteral(b)) => a.is_identical_with(*b),
                (Self::IntegerLiteral(a), Self::IntegerLiteral(b)) => a.is_identical_with(*b),
                (Self::DecimalLiteral(a), Self::DecimalLiteral(b)) => a.is_identical_with(*b),
                (Self::DateTimeLiteral(a), Self::DateTimeLiteral(b)) => a.is_identical_with(*b),
                (Self::TimeLiteral(a), Self::TimeLiteral(b)) => a.is_identical_with(*b),
                (Self::DateLiteral(a), Self::DateLiteral(b)) => a.is_identical_with(*b),
                (Self::GYearMonthLiteral(a), Self::GYearMonthLiteral(b)) => a.is_identical_with(*b),
                (Self::GYearLiteral(a), Self::GYearLiteral(b)) => a.is_identical_with(*b),
                (Self::GMonthDayLiteral(a), Self::GMonthDayLiteral(b)) => a.is_identical_with(*b),
                (Self::GMonthLiteral(a), Self::GMonthLiteral(b)) => a.is_identical_with(*b),
                (Self::GDayLiteral(a), Self::GDayLiteral(b)) => a.is_identical_with(*b),
                (Self::DurationLiteral(a), Self::DurationLiteral(b)) => a.is_identical_with(*b),
                (Self::YearMonthDurationLiteral(a), Self::YearMonthDurationLiteral(b)) => {
                    a.is_identical_with(*b)
                }
                (Self::DayTimeDurationLiteral(a), Self::DayTimeDurationLiteral(b)) => {
                    a.is_identical_with(*b)
                }
                #[cfg(feature = "rdf-12")]
                (Self::Triple(a), Self::Triple(b)) => a == b,
                (_, _) => unreachable!(),
            }
    }
}

impl Eq for EncodedTerm {}

impl Hash for EncodedTerm {
    fn hash<H: Hasher>(&self, state: &mut H) {
        discriminant(self).hash(state);
        match self {
            Self::NamedNode { iri_id } => iri_id.hash(state),
            Self::NumericalBlankNode { id } => id.hash(state),
            Self::SmallBlankNode(id) => id.hash(state),
            Self::BigBlankNode { id_id } => id_id.hash(state),
            Self::DefaultGraph => (),
            Self::SmallStringLiteral(value) => value.hash(state),
            Self::BigStringLiteral { value_id } => value_id.hash(state),
            Self::SmallSmallLangStringLiteral { value, language } => {
                value.hash(state);
                language.hash(state);
            }
            Self::SmallBigLangStringLiteral { value, language_id } => {
                value.hash(state);
                language_id.hash(state);
            }
            Self::BigSmallLangStringLiteral { value_id, language } => {
                value_id.hash(state);
                language.hash(state);
            }
            Self::BigBigLangStringLiteral {
                value_id,
                language_id,
            } => {
                value_id.hash(state);
                language_id.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallSmallDirLangStringLiteral { value, language } => {
                value.hash(state);
                language.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallBigDirLangStringLiteral { value, language_id } => {
                value.hash(state);
                language_id.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrBigSmallDirLangStringLiteral { value_id, language } => {
                value_id.hash(state);
                language.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrBigBigDirLangStringLiteral {
                value_id,
                language_id,
            } => {
                value_id.hash(state);
                language_id.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::RtlSmallSmallDirLangStringLiteral { value, language } => {
                value.hash(state);
                language.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::RtlSmallBigDirLangStringLiteral { value, language_id } => {
                value.hash(state);
                language_id.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::RtlBigSmallDirLangStringLiteral { value_id, language } => {
                value_id.hash(state);
                language.hash(state);
            }
            #[cfg(feature = "rdf-12")]
            Self::RtlBigBigDirLangStringLiteral {
                value_id,
                language_id,
            } => {
                value_id.hash(state);
                language_id.hash(state);
            }
            Self::SmallTypedLiteral { value, datatype_id } => {
                value.hash(state);
                datatype_id.hash(state);
            }
            Self::BigTypedLiteral {
                value_id,
                datatype_id,
            } => {
                value_id.hash(state);
                datatype_id.hash(state);
            }
            Self::BooleanLiteral(value) => value.hash(state),
            Self::FloatLiteral(value) => value.to_be_bytes().hash(state),
            Self::DoubleLiteral(value) => value.to_be_bytes().hash(state),
            Self::IntegerLiteral(value) => value.hash(state),
            Self::DecimalLiteral(value) => value.hash(state),
            Self::DateTimeLiteral(value) => value.hash(state),
            Self::TimeLiteral(value) => value.hash(state),
            Self::DateLiteral(value) => value.hash(state),
            Self::GYearMonthLiteral(value) => value.hash(state),
            Self::GYearLiteral(value) => value.hash(state),
            Self::GMonthDayLiteral(value) => value.hash(state),
            Self::GDayLiteral(value) => value.hash(state),
            Self::GMonthLiteral(value) => value.hash(state),
            Self::DurationLiteral(value) => value.hash(state),
            Self::YearMonthDurationLiteral(value) => value.hash(state),
            Self::DayTimeDurationLiteral(value) => value.hash(state),
            #[cfg(feature = "rdf-12")]
            Self::Triple(value) => value.hash(state),
        }
    }
}

impl EncodedTerm {
    pub fn is_default_graph(&self) -> bool {
        matches!(self, Self::DefaultGraph)
    }
}
impl From<NamedNodeRef<'_>> for EncodedTerm {
    fn from(named_node: NamedNodeRef<'_>) -> Self {
        Self::NamedNode {
            iri_id: StrHash::new(named_node.as_str()),
        }
    }
}

impl From<BlankNodeRef<'_>> for EncodedTerm {
    fn from(blank_node: BlankNodeRef<'_>) -> Self {
        if let Some(id) = blank_node.unique_id() {
            Self::NumericalBlankNode {
                id: id.to_be_bytes(),
            }
        } else {
            let id = blank_node.as_str();
            if let Ok(id) = id.try_into() {
                Self::SmallBlankNode(id)
            } else {
                Self::BigBlankNode {
                    id_id: StrHash::new(id),
                }
            }
        }
    }
}

impl From<LiteralRef<'_>> for EncodedTerm {
    fn from(literal: LiteralRef<'_>) -> Self {
        let value = literal.value();
        let datatype = literal.datatype().as_str();
        // RDF term identity includes the lexical form and declared datatype.
        // Numeric values belong to expression evaluation, not storage keys.
        if cfg!(feature = "exact-term-storage") && literal.has_explicit_datatype() {
            return if let Ok(value) = SmallString::try_from(value) {
                Self::SmallTypedLiteral {
                    value,
                    datatype_id: StrHash::new(datatype),
                }
            } else {
                Self::BigTypedLiteral {
                    value_id: StrHash::new(value),
                    datatype_id: StrHash::new(datatype),
                }
            };
        }
        let native_encoding = match datatype {
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#langString" => {
                literal.language_tag().map(|language| {
                    if let Ok(value) = SmallString::try_from(value) {
                        if let Ok(language) = SmallLanguage::try_from(language) {
                            Self::SmallSmallLangStringLiteral { value, language }
                        } else {
                            Self::SmallBigLangStringLiteral {
                                value,
                                language_id: language.into(),
                            }
                        }
                    } else if let Ok(language) = SmallLanguage::try_from(language) {
                        Self::BigSmallLangStringLiteral {
                            value_id: StrHash::new(value),
                            language,
                        }
                    } else {
                        Self::BigBigLangStringLiteral {
                            value_id: StrHash::new(value),
                            language_id: language.into(),
                        }
                    }
                })
            }
            #[cfg(feature = "rdf-12")]
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#dirLangString" => literal
                .language_tag()
                .and_then(|l| Some((l, literal.direction()?)))
                .map(|(language, direction)| {
                    if let Ok(value) = SmallString::try_from(value) {
                        if let Ok(language) = SmallLanguage::try_from(language) {
                            match direction {
                                BaseDirection::Ltr => {
                                    Self::LtrSmallSmallDirLangStringLiteral { value, language }
                                }
                                BaseDirection::Rtl => {
                                    Self::RtlSmallSmallDirLangStringLiteral { value, language }
                                }
                            }
                        } else {
                            match direction {
                                BaseDirection::Ltr => Self::LtrSmallBigDirLangStringLiteral {
                                    value,
                                    language_id: language.into(),
                                },
                                BaseDirection::Rtl => Self::RtlSmallBigDirLangStringLiteral {
                                    value,
                                    language_id: language.into(),
                                },
                            }
                        }
                    } else if let Ok(language) = SmallLanguage::try_from(language) {
                        match direction {
                            BaseDirection::Ltr => Self::LtrBigSmallDirLangStringLiteral {
                                value_id: StrHash::new(value),
                                language,
                            },
                            BaseDirection::Rtl => Self::RtlBigSmallDirLangStringLiteral {
                                value_id: StrHash::new(value),
                                language,
                            },
                        }
                    } else {
                        match direction {
                            BaseDirection::Ltr => Self::LtrBigBigDirLangStringLiteral {
                                value_id: StrHash::new(value),
                                language_id: language.into(),
                            },
                            BaseDirection::Rtl => Self::RtlBigBigDirLangStringLiteral {
                                value_id: StrHash::new(value),
                                language_id: language.into(),
                            },
                        }
                    }
                }),
            "http://www.w3.org/2001/XMLSchema#boolean" => parse_boolean_str(value),
            "http://www.w3.org/2001/XMLSchema#string" => {
                Some(if let Ok(value) = SmallString::try_from(value) {
                    Self::SmallStringLiteral(value)
                } else {
                    Self::BigStringLiteral {
                        value_id: StrHash::new(value),
                    }
                })
            }
            "http://www.w3.org/2001/XMLSchema#float" => parse_float_str(value),
            "http://www.w3.org/2001/XMLSchema#double" => parse_double_str(value),
            "http://www.w3.org/2001/XMLSchema#integer"
            | "http://www.w3.org/2001/XMLSchema#byte"
            | "http://www.w3.org/2001/XMLSchema#short"
            | "http://www.w3.org/2001/XMLSchema#int"
            | "http://www.w3.org/2001/XMLSchema#long"
            | "http://www.w3.org/2001/XMLSchema#unsignedByte"
            | "http://www.w3.org/2001/XMLSchema#unsignedShort"
            | "http://www.w3.org/2001/XMLSchema#unsignedInt"
            | "http://www.w3.org/2001/XMLSchema#unsignedLong"
            | "http://www.w3.org/2001/XMLSchema#positiveInteger"
            | "http://www.w3.org/2001/XMLSchema#negativeInteger"
            | "http://www.w3.org/2001/XMLSchema#nonPositiveInteger"
            | "http://www.w3.org/2001/XMLSchema#nonNegativeInteger" => parse_integer_str(value),
            "http://www.w3.org/2001/XMLSchema#decimal" => parse_decimal_str(value),
            "http://www.w3.org/2001/XMLSchema#dateTime"
            | "http://www.w3.org/2001/XMLSchema#dateTimeStamp" => parse_date_time_str(value),
            "http://www.w3.org/2001/XMLSchema#time" => parse_time_str(value),
            "http://www.w3.org/2001/XMLSchema#date" => parse_date_str(value),
            "http://www.w3.org/2001/XMLSchema#gYearMonth" => parse_g_year_month_str(value),
            "http://www.w3.org/2001/XMLSchema#gYear" => parse_g_year_str(value),
            "http://www.w3.org/2001/XMLSchema#gMonthDay" => parse_g_month_day_str(value),
            "http://www.w3.org/2001/XMLSchema#gDay" => parse_g_day_str(value),
            "http://www.w3.org/2001/XMLSchema#gMonth" => parse_g_month_str(value),
            "http://www.w3.org/2001/XMLSchema#duration" => parse_duration_str(value),
            "http://www.w3.org/2001/XMLSchema#yearMonthDuration" => {
                parse_year_month_duration_str(value)
            }
            "http://www.w3.org/2001/XMLSchema#dayTimeDuration" => {
                parse_day_time_duration_str(value)
            }
            _ => None,
        };
        match native_encoding {
            Some(term) => term,
            None => {
                if let Ok(value) = SmallString::try_from(value) {
                    Self::SmallTypedLiteral {
                        value,
                        datatype_id: StrHash::new(datatype),
                    }
                } else {
                    Self::BigTypedLiteral {
                        value_id: StrHash::new(value),
                        datatype_id: StrHash::new(datatype),
                    }
                }
            }
        }
    }
}

impl From<NamedOrBlankNodeRef<'_>> for EncodedTerm {
    fn from(term: NamedOrBlankNodeRef<'_>) -> Self {
        match term {
            NamedOrBlankNodeRef::NamedNode(named_node) => named_node.into(),
            NamedOrBlankNodeRef::BlankNode(blank_node) => blank_node.into(),
        }
    }
}

impl From<TermRef<'_>> for EncodedTerm {
    fn from(term: TermRef<'_>) -> Self {
        match term {
            TermRef::NamedNode(named_node) => named_node.into(),
            TermRef::BlankNode(blank_node) => blank_node.into(),
            TermRef::Literal(literal) => literal.into(),
            #[cfg(feature = "rdf-12")]
            TermRef::Triple(triple) => triple.as_ref().into(),
        }
    }
}

impl From<GraphNameRef<'_>> for EncodedTerm {
    fn from(name: GraphNameRef<'_>) -> Self {
        match name {
            GraphNameRef::NamedNode(named_node) => named_node.into(),
            GraphNameRef::BlankNode(blank_node) => blank_node.into(),
            GraphNameRef::DefaultGraph => Self::DefaultGraph,
        }
    }
}

#[cfg(feature = "rdf-12")]
impl From<TripleRef<'_>> for EncodedTerm {
    fn from(triple: TripleRef<'_>) -> Self {
        Self::Triple(EncodedTriple::from(triple).id())
    }
}

#[cfg(feature = "rdf-12")]
#[derive(Eq, PartialEq, Debug, Clone, Hash)]
pub struct EncodedTriple {
    pub subject: EncodedTerm,
    pub predicate: EncodedTerm,
    pub object: EncodedTerm,
}

#[cfg(feature = "rdf-12")]
impl EncodedTriple {
    /// Prefix of an interned triple's dictionary entry; never a valid RDF lexical form start.
    const KEY_PREFIX: &'static str = "\u{0}rdf12-triple:";

    pub fn new(subject: EncodedTerm, predicate: EncodedTerm, object: EncodedTerm) -> Self {
        Self {
            subject,
            predicate,
            object,
        }
    }

    /// TURBO-PATCH: the dictionary entry of this triple: its three encoded
    /// components in the binary term encoding, hex-encoded. Encodings are
    /// canonical, so equal triples share one key and therefore one id. Language tags
    /// are in lower case.
    pub fn key(&self) -> String {
        let mut bytes = Vec::new();
        crate::storage::binary_encoder::write_term(&mut bytes, &self.subject);
        crate::storage::binary_encoder::write_term(&mut bytes, &self.predicate);
        crate::storage::binary_encoder::write_term(&mut bytes, &self.object);
        let mut key = String::with_capacity(Self::KEY_PREFIX.len() + 2 * bytes.len());
        key.push_str(Self::KEY_PREFIX);
        Self::push_hex(&mut key, &bytes);
        key
    }

    fn push_hex(key: &mut String, bytes: &[u8]) {
        for byte in bytes {
            key.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            key.push(char::from(b"0123456789abcdef"[usize::from(byte & 15)]));
        }
    }

    /// The dictionary entry with the spelling of the language tags after the terms.
    pub fn spelled_key(&self) -> String {
        let mut key = self.key();
        Self::push_hex(&mut key, &self.written_spelling());
        key
    }

    /// The interned id of this triple term.
    pub fn id(&self) -> TripleId {
        let key = self.key();
        let id = StrHash::new(&key);
        let spelling = self.written_spelling();
        if spelling.is_empty() {
            return TripleId::from_lower_case(id);
        }
        TripleId::new(id, StrHash::new(&self.spelled_key()))
    }

    /// Parses a dictionary entry written by [`Self::key`] or [`Self::spelled_key`].
    pub fn from_key(key: &str) -> Result<Self, StorageError> {
        use crate::storage::binary_encoder::TermReader;
        let corrupt = || CorruptionError::msg("Invalid interned triple term entry");
        let hex = key.strip_prefix(Self::KEY_PREFIX).ok_or_else(corrupt)?;
        if hex.len() % 2 != 0 {
            return Err(corrupt().into());
        }
        let digit = |c: u8| match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            _ => Err(corrupt()),
        };
        let bytes = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| Ok((digit(pair[0])? << 4) | digit(pair[1])?))
            .collect::<Result<Vec<u8>, CorruptionError>>()?;
        let mut input = bytes.as_slice();
        let mut triple = Self::new(input.read_term()?, input.read_term()?, input.read_term()?);
        triple.read_spelling(input)?;
        Ok(triple)
    }

    /// Resolves an interned triple id through a dictionary lookup.
    pub fn resolve(lookup: &(impl StrLookup + ?Sized), id: &TripleId) -> Result<Self, StorageError> {
        let key = lookup.get_str(id.entry())?.ok_or_else(|| {
            CorruptionError::msg("Interned triple term is missing from the dictionary")
        })?;
        Self::from_key(&key)
    }
}

#[cfg(feature = "rdf-12")]
impl From<TripleRef<'_>> for EncodedTriple {
    fn from(triple: TripleRef<'_>) -> Self {
        Self {
            subject: triple.subject.into(),
            predicate: triple.predicate.into(),
            object: triple.object.into(),
        }
    }
}

#[derive(Eq, PartialEq, Debug, Clone, Hash)]
pub struct EncodedQuad {
    pub subject: EncodedTerm,
    pub predicate: EncodedTerm,
    pub object: EncodedTerm,
    pub graph_name: EncodedGraphName,
}

impl EncodedQuad {
    pub fn new(
        subject: EncodedTerm,
        predicate: EncodedTerm,
        object: EncodedTerm,
        graph_name: EncodedGraphName,
    ) -> Self {
        Self {
            subject,
            predicate,
            object,
            graph_name,
        }
    }
}

impl From<QuadRef<'_>> for EncodedQuad {
    fn from(quad: QuadRef<'_>) -> Self {
        GeneralizedQuadRef::from(quad).into()
    }
}

impl From<GeneralizedQuadRef<'_>> for EncodedQuad {
    fn from(quad: GeneralizedQuadRef<'_>) -> Self {
        Self {
            subject: quad.subject.into(),
            predicate: quad.predicate.into(),
            object: quad.object.into(),
            graph_name: quad.graph_name.into(),
        }
    }
}

pub trait StrLookup {
    fn get_str(&self, key: &StrHash) -> Result<Option<String>, StorageError>;
}

pub fn insert_term<F: FnMut(&StrHash, &str)>(
    term: TermRef<'_>,
    encoded: &EncodedTerm,
    insert_str: &mut F,
) {
    match term {
        TermRef::NamedNode(node) => {
            let EncodedTerm::NamedNode { iri_id } = encoded else {
                unreachable!("Invalid named node encoding: {encoded:?}");
            };
            insert_str(iri_id, node.as_str());
        }
        TermRef::BlankNode(node) => match encoded {
            EncodedTerm::BigBlankNode { id_id } => {
                insert_str(id_id, node.as_str());
            }
            EncodedTerm::SmallBlankNode(..) | EncodedTerm::NumericalBlankNode { .. } => (),
            _ => unreachable!("Invalid named node encoding: {encoded:?}"),
        },
        TermRef::Literal(literal) => match encoded {
            EncodedTerm::BigStringLiteral { value_id }
            | EncodedTerm::BigSmallLangStringLiteral { value_id, .. } => {
                insert_str(value_id, literal.value());
            }
            EncodedTerm::SmallBigLangStringLiteral { language_id, .. } => {
                let Some(language) = literal.language_tag() else {
                    unreachable!("Invalid literal encoding: {encoded:?} for {term}");
                };
                insert_str(language_id.id(), &lower_case(language));
            }
            EncodedTerm::BigBigLangStringLiteral {
                value_id,
                language_id,
            } => {
                insert_str(value_id, literal.value());
                let Some(language) = literal.language_tag() else {
                    unreachable!("Invalid literal encoding: {encoded:?} for {term}");
                };
                insert_str(language_id.id(), &lower_case(language));
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlBigSmallDirLangStringLiteral { value_id, .. }
            | EncodedTerm::LtrBigSmallDirLangStringLiteral { value_id, .. } => {
                insert_str(value_id, literal.value());
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlSmallBigDirLangStringLiteral { language_id, .. }
            | EncodedTerm::LtrSmallBigDirLangStringLiteral { language_id, .. } => {
                let Some(language) = literal.language_tag() else {
                    unreachable!("Invalid literal encoding: {encoded:?} for {term}");
                };
                insert_str(language_id.id(), &lower_case(language));
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlBigBigDirLangStringLiteral {
                value_id,
                language_id,
            }
            | EncodedTerm::LtrBigBigDirLangStringLiteral {
                value_id,
                language_id,
            } => {
                insert_str(value_id, literal.value());
                let Some(language) = literal.language_tag() else {
                    unreachable!("Invalid literal encoding: {encoded:?} for {term}");
                };
                insert_str(language_id.id(), &lower_case(language));
            }
            EncodedTerm::SmallTypedLiteral { datatype_id, .. } => {
                insert_str(datatype_id, literal.datatype().as_str());
            }
            EncodedTerm::BigTypedLiteral {
                value_id,
                datatype_id,
            } => {
                insert_str(value_id, literal.value());
                insert_str(datatype_id, literal.datatype().as_str());
            }
            EncodedTerm::SmallStringLiteral(..)
            | EncodedTerm::SmallSmallLangStringLiteral { .. }
            | EncodedTerm::BooleanLiteral(..)
            | EncodedTerm::FloatLiteral(..)
            | EncodedTerm::DoubleLiteral(..)
            | EncodedTerm::IntegerLiteral(..)
            | EncodedTerm::DecimalLiteral(..)
            | EncodedTerm::DateTimeLiteral(..)
            | EncodedTerm::TimeLiteral(..)
            | EncodedTerm::DateLiteral(..)
            | EncodedTerm::GYearMonthLiteral(..)
            | EncodedTerm::GYearLiteral(..)
            | EncodedTerm::GMonthDayLiteral(..)
            | EncodedTerm::GDayLiteral(..)
            | EncodedTerm::GMonthLiteral(..)
            | EncodedTerm::DurationLiteral(..)
            | EncodedTerm::YearMonthDurationLiteral(..)
            | EncodedTerm::DayTimeDurationLiteral(..) => (),
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlSmallSmallDirLangStringLiteral { .. }
            | EncodedTerm::LtrSmallSmallDirLangStringLiteral { .. } => (),
            _ => unreachable!("Invalid literal encoding: {encoded:?} for {term}"),
        },
        #[cfg(feature = "rdf-12")]
        TermRef::Triple(triple) => {
            let EncodedTerm::Triple(id) = encoded else {
                unreachable!("Invalid triple term encoding: {encoded:?}");
            };
            let nested = EncodedTriple::from(triple.as_ref());
            insert_term(triple.subject.as_ref().into(), &nested.subject, insert_str);
            insert_term(
                triple.predicate.as_ref().into(),
                &nested.predicate,
                insert_str,
            );
            insert_term(triple.object.as_ref(), &nested.object, insert_str);
            insert_str(id.id(), &nested.key());
            if encoded.has_capitals() {
                insert_str(id.entry(), &nested.spelled_key());
            }
        }
    }
}

pub fn parse_boolean_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::BooleanLiteral).ok()
}

pub fn parse_float_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::FloatLiteral).ok()
}

pub fn parse_double_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::DoubleLiteral).ok()
}

pub fn parse_integer_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::IntegerLiteral).ok()
}

pub fn parse_decimal_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::DecimalLiteral).ok()
}

pub fn parse_date_time_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::DateTimeLiteral).ok()
}

pub fn parse_time_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::TimeLiteral).ok()
}

pub fn parse_date_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::DateLiteral).ok()
}

pub fn parse_g_year_month_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::GYearMonthLiteral).ok()
}

pub fn parse_g_year_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::GYearLiteral).ok()
}

pub fn parse_g_month_day_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::GMonthDayLiteral).ok()
}

pub fn parse_g_day_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::GDayLiteral).ok()
}

pub fn parse_g_month_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::GMonthLiteral).ok()
}

pub fn parse_duration_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::DurationLiteral).ok()
}

pub fn parse_year_month_duration_str(value: &str) -> Option<EncodedTerm> {
    value
        .parse()
        .map(EncodedTerm::YearMonthDurationLiteral)
        .ok()
}

pub fn parse_day_time_duration_str(value: &str) -> Option<EncodedTerm> {
    value.parse().map(EncodedTerm::DayTimeDurationLiteral).ok()
}

pub trait Decoder: StrLookup {
    fn decode_term(&self, encoded: &EncodedTerm) -> Result<Term, StorageError>;

    fn decode_named_or_blank_node(
        &self,
        encoded: &EncodedTerm,
    ) -> Result<NamedOrBlankNode, StorageError> {
        match self.decode_term(encoded)? {
            Term::NamedNode(named_node) => Ok(named_node.into()),
            Term::BlankNode(blank_node) => Ok(blank_node.into()),
            Term::Literal(_) => Err(CorruptionError::msg(
                "A literal has been found instead of a named or blank node",
            )
            .into()),
            #[cfg(feature = "rdf-12")]
            Term::Triple(_) => Err(CorruptionError::msg(
                "A triple has been found instead of a named or blank node",
            )
            .into()),
        }
    }

    fn decode_named_node(&self, encoded: &EncodedTerm) -> Result<NamedNode, StorageError> {
        match self.decode_term(encoded)? {
            Term::NamedNode(named_node) => Ok(named_node),
            Term::BlankNode(_) => Err(CorruptionError::msg(
                "A blank node has been found instead of a named node",
            )
            .into()),
            Term::Literal(_) => {
                Err(CorruptionError::msg("A literal has been found instead of a named node").into())
            }
            #[cfg(feature = "rdf-12")]
            Term::Triple(_) => {
                Err(CorruptionError::msg("A triple has been found instead of a named node").into())
            }
        }
    }

    #[cfg(feature = "rdf-12")]
    fn decode_triple(&self, encoded: &EncodedTriple) -> Result<Triple, StorageError> {
        Ok(Triple::new(
            self.decode_named_or_blank_node(&encoded.subject)?,
            self.decode_named_node(&encoded.predicate)?,
            self.decode_term(&encoded.object)?,
        ))
    }

    fn decode_quad(&self, encoded: &EncodedQuad) -> Result<Quad, StorageError> {
        match &encoded.subject {
            EncodedTerm::DefaultGraph
            | EncodedTerm::NamedNode { .. }
            | EncodedTerm::NumericalBlankNode { .. }
            | EncodedTerm::SmallBlankNode(_)
            | EncodedTerm::BigBlankNode { .. } => (),
            _ => {
                return Err(GeneralizedNarrowingError::new(GeneralizedTermPosition::Subject).into());
            }
        }
        let subject = self.decode_named_or_blank_node(&encoded.subject)?;
        match &encoded.predicate {
            EncodedTerm::DefaultGraph | EncodedTerm::NamedNode { .. } => (),
            _ => {
                return Err(
                    GeneralizedNarrowingError::new(GeneralizedTermPosition::Predicate).into(),
                );
            }
        }
        Ok(Quad::new(
            subject,
            self.decode_named_node(&encoded.predicate)?,
            self.decode_term(&encoded.object)?,
            self.decode_graph_name(&encoded.graph_name.into())?,
        ))
    }

    fn decode_generalized_quad(
        &self,
        encoded: &EncodedQuad,
    ) -> Result<GeneralizedQuad, StorageError> {
        Ok(GeneralizedQuad::new(
            self.decode_term(&encoded.subject)?,
            self.decode_term(&encoded.predicate)?,
            self.decode_term(&encoded.object)?,
            self.decode_graph_name(&encoded.graph_name.into())?,
        ))
    }

    fn decode_graph_name(&self, encoded: &EncodedTerm) -> Result<GraphName, StorageError> {
        Ok(if *encoded == EncodedTerm::DefaultGraph {
            GraphName::DefaultGraph
        } else {
            match self.decode_term(encoded)? {
                Term::NamedNode(named_node) => named_node.into(),
                Term::BlankNode(blank_node) => blank_node.into(),
                Term::Literal(_) => {
                    return Err(CorruptionError::msg("A literal is not a valid graph name").into());
                }
                #[cfg(feature = "rdf-12")]
                Term::Triple(_) => {
                    return Err(CorruptionError::msg("A triple is not a valid graph name").into());
                }
            }
        })
    }
}

impl<S: StrLookup> Decoder for S {
    fn decode_term(&self, encoded: &EncodedTerm) -> Result<Term, StorageError> {
        match encoded {
            EncodedTerm::DefaultGraph => {
                Err(CorruptionError::msg("The default graph tag is not a valid term").into())
            }
            EncodedTerm::NamedNode { iri_id } => {
                Ok(NamedNode::new_unchecked(get_required_str(self, iri_id)?).into())
            }
            EncodedTerm::NumericalBlankNode { id } => {
                Ok(BlankNode::new_from_unique_id(u128::from_be_bytes(*id)).into())
            }
            EncodedTerm::SmallBlankNode(id) => Ok(BlankNode::new_unchecked(id.as_str()).into()),
            EncodedTerm::BigBlankNode { id_id } => {
                Ok(BlankNode::new_unchecked(get_required_str(self, id_id)?).into())
            }
            EncodedTerm::SmallStringLiteral(value) => {
                Ok(Literal::new_simple_literal(*value).into())
            }
            EncodedTerm::BigStringLiteral { value_id } => {
                Ok(Literal::new_simple_literal(get_required_str(self, value_id)?).into())
            }
            EncodedTerm::SmallSmallLangStringLiteral { value, language } => {
                Ok(Literal::new_language_tagged_literal_unchecked(*value, language.text()).into())
            }
            EncodedTerm::SmallBigLangStringLiteral { value, language_id } => {
                Ok(Literal::new_language_tagged_literal_unchecked(
                    *value,
                    get_required_language(self, *language_id)?,
                )
                .into())
            }
            EncodedTerm::BigSmallLangStringLiteral { value_id, language } => {
                Ok(Literal::new_language_tagged_literal_unchecked(
                    get_required_str(self, value_id)?,
                    language.text(),
                )
                .into())
            }
            EncodedTerm::BigBigLangStringLiteral {
                value_id,
                language_id,
            } => Ok(Literal::new_language_tagged_literal_unchecked(
                get_required_str(self, value_id)?,
                get_required_language(self, *language_id)?,
            )
            .into()),
            #[cfg(feature = "rdf-12")]
            EncodedTerm::LtrSmallSmallDirLangStringLiteral { value, language } => {
                Ok(Literal::new_directional_language_tagged_literal_unchecked(
                    *value,
                    language.text(),
                    BaseDirection::Ltr,
                )
                .into())
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::LtrSmallBigDirLangStringLiteral { value, language_id } => {
                Ok(Literal::new_directional_language_tagged_literal_unchecked(
                    *value,
                    get_required_language(self, *language_id)?,
                    BaseDirection::Ltr,
                )
                .into())
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::LtrBigSmallDirLangStringLiteral { value_id, language } => {
                Ok(Literal::new_directional_language_tagged_literal_unchecked(
                    get_required_str(self, value_id)?,
                    language.text(),
                    BaseDirection::Ltr,
                )
                .into())
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::LtrBigBigDirLangStringLiteral {
                value_id,
                language_id,
            } => Ok(Literal::new_directional_language_tagged_literal_unchecked(
                get_required_str(self, value_id)?,
                get_required_language(self, *language_id)?,
                BaseDirection::Ltr,
            )
            .into()),
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlSmallSmallDirLangStringLiteral { value, language } => {
                Ok(Literal::new_directional_language_tagged_literal_unchecked(
                    *value,
                    language.text(),
                    BaseDirection::Rtl,
                )
                .into())
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlSmallBigDirLangStringLiteral { value, language_id } => {
                Ok(Literal::new_directional_language_tagged_literal_unchecked(
                    *value,
                    get_required_language(self, *language_id)?,
                    BaseDirection::Rtl,
                )
                .into())
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlBigSmallDirLangStringLiteral { value_id, language } => {
                Ok(Literal::new_directional_language_tagged_literal_unchecked(
                    get_required_str(self, value_id)?,
                    language.text(),
                    BaseDirection::Rtl,
                )
                .into())
            }
            #[cfg(feature = "rdf-12")]
            EncodedTerm::RtlBigBigDirLangStringLiteral {
                value_id,
                language_id,
            } => Ok(Literal::new_directional_language_tagged_literal_unchecked(
                get_required_str(self, value_id)?,
                get_required_language(self, *language_id)?,
                BaseDirection::Rtl,
            )
            .into()),
            EncodedTerm::SmallTypedLiteral { value, datatype_id } => {
                Ok(Literal::new_typed_literal(
                    *value,
                    NamedNode::new_unchecked(get_required_str(self, datatype_id)?),
                )
                .into())
            }
            EncodedTerm::BigTypedLiteral {
                value_id,
                datatype_id,
            } => Ok(Literal::new_typed_literal(
                get_required_str(self, value_id)?,
                NamedNode::new_unchecked(get_required_str(self, datatype_id)?),
            )
            .into()),
            EncodedTerm::BooleanLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::FloatLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::DoubleLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::IntegerLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::DecimalLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::DateTimeLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::DateLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::TimeLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::GYearMonthLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::GYearLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::GMonthDayLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::GDayLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::GMonthLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::DurationLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::YearMonthDurationLiteral(value) => Ok(Literal::from(*value).into()),
            EncodedTerm::DayTimeDurationLiteral(value) => Ok(Literal::from(*value).into()),
            #[cfg(feature = "rdf-12")]
            EncodedTerm::Triple(id) => {
                Ok(self.decode_triple(&EncodedTriple::resolve(self, id)?)?.into())
            }
        }
    }
}

fn get_required_language<L: StrLookup>(
    lookup: &L,
    language: LongLanguage,
) -> Result<String, StorageError> {
    let text = get_required_str(lookup, language.id())?;
    Ok(language.respell(&text).unwrap_or(text))
}

fn get_required_str<L: StrLookup>(lookup: &L, id: &StrHash) -> Result<String, StorageError> {
    Ok(lookup.get_str(id)?.ok_or_else(|| {
        CorruptionError::new(format!(
            "Not able to find the string with id {id:?} in the string store"
        ))
    })?)
}

#[derive(Default)]
pub struct StrHashHasher {
    value: u64,
}

impl Hasher for StrHashHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.value
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("Must only be used on StrHash")
    }

    #[inline]
    #[expect(clippy::cast_possible_truncation)]
    fn write_u128(&mut self, i: u128) {
        self.value = i as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TURBO-PATCH: encoded terms stay plain data, so scans copy rows without
    /// reference counting or drop glue (interned triples, not `Arc`s).
    #[test]
    fn encoded_terms_need_no_drop() {
        assert!(!std::mem::needs_drop::<EncodedTerm>());
    }

    #[cfg(feature = "rdf-12")]
    #[test]
    fn interned_triple_keys_round_trip_and_identify_equal_triples() {
        use oxrdf::{Literal, NamedNode, Triple};
        let inner = Triple::new(
            NamedNode::new_unchecked("urn:s"),
            NamedNode::new_unchecked("urn:p"),
            Literal::new_simple_literal("a long enough literal to need a dictionary entry"),
        );
        let outer = Triple::new(NamedNode::new_unchecked("urn:a"), NamedNode::new_unchecked("urn:b"), inner);
        let encoded = EncodedTriple::from(outer.as_ref());
        assert_eq!(EncodedTriple::from_key(&encoded.key()).unwrap(), encoded);
        assert_eq!(EncodedTerm::from(outer.as_ref()), EncodedTerm::Triple(encoded.id()));
        assert!(EncodedTriple::from_key("not a key").is_err());
    }
    #[cfg(target_pointer_width = "64")]
    use std::mem::{align_of, size_of};

    #[cfg(not(feature = "exact-term-storage"))]
    #[test]
    fn str_hash_stability() {
        const EMPTY_HASH: [u8; 16] = [
            244, 242, 206, 212, 71, 171, 2, 66, 125, 224, 163, 128, 71, 215, 73, 80,
        ];

        const FOO_HASH: [u8; 16] = [
            177, 216, 59, 176, 7, 47, 87, 243, 76, 253, 150, 32, 126, 153, 216, 19,
        ];

        assert_eq!(StrHash::new("").to_be_bytes(), EMPTY_HASH);
        assert_eq!(StrHash::from_be_bytes(EMPTY_HASH).to_be_bytes(), EMPTY_HASH);

        assert_eq!(StrHash::new("foo").to_be_bytes(), FOO_HASH);
        assert_eq!(StrHash::from_be_bytes(FOO_HASH).to_be_bytes(), FOO_HASH);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn test_size_and_alignment() {
        assert_eq!(size_of::<EncodedTerm>(), 40);
        assert_eq!(size_of::<EncodedGraphName>(), 17);
        assert_eq!(size_of::<EncodedQuad>(), 144);
        assert_eq!(align_of::<EncodedTerm>(), 8);
    }
}
