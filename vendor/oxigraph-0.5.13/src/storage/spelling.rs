//! TURBO-PATCH: how language tags are written, next to what identifies them.
//!
//! `en-GB` and `en-gb` are one tag, so ids, storage keys, equality and hashes use lower
//! case. The capitals travel with the encoded term, in bytes that it has to spare, and
//! on disk in the value of the index entry, which is empty when there are none.
#[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
use super::error::{CorruptionError, StorageError};
use super::numeric_encoder::{EncodedQuad, EncodedTerm, StrHash};
#[cfg(feature = "rdf-12")]
use super::numeric_encoder::EncodedTriple;
use super::small_string::{BadSmallStringError, SmallString};
use crate::model::Language;
use std::borrow::Cow;
use std::hash::{Hash, Hasher};

/// The text of a tag in lower case, as the dictionary has it.
pub fn lower_case(language: Language<&str>) -> Cow<'_, str> {
    let text = language.text();
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        text.to_ascii_lowercase().into()
    } else {
        text.into()
    }
}

/// Which letters of a language tag are capitals: one bit for each.
///
/// Letters after the 56th are kept in lower case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capitals([u8; Self::BYTES]);

impl Capitals {
    const BYTES: usize = 7;
    const NONE: Self = Self([0; Self::BYTES]);

    fn of(text: &str) -> Self {
        let mut capitals = Self::NONE;
        for (byte, letters) in capitals.0.iter_mut().zip(text.as_bytes().chunks(8)) {
            for (bit, letter) in letters.iter().enumerate() {
                *byte |= u8::from(letter.is_ascii_uppercase()) << bit;
            }
        }
        capitals
    }

    fn is_none(self) -> bool {
        self == Self::NONE
    }

    /// The places of the capitals, from the first.
    #[inline]
    fn places(self) -> impl Iterator<Item = usize> {
        let mut bytes = [0; 8];
        bytes[..Self::BYTES].copy_from_slice(&self.0);
        let mut bits = u64::from_le_bytes(bytes);
        std::iter::from_fn(move || {
            let place = bits.trailing_zeros();
            // Takes the lowest bit away; without one, there is no place.
            bits &= bits.checked_sub(1)?;
            Some(place as usize)
        })
    }

    /// `text`, an ASCII tag in lower case, with these capitals.
    fn write(self, text: &str) -> String {
        text.chars()
            .enumerate()
            .map(|(index, letter)| {
                let byte = self.0.get(index / 8).copied().unwrap_or_default();
                if byte >> (index % 8) & 1 == 1 {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                }
            })
            .collect()
    }
}

/// A language tag of at most 15 bytes, inside the encoded term: in lower case, so that
/// equality and hashes are those of the text, and the capitals beside it.
#[derive(Debug, Clone, Copy)]
pub struct SmallLanguage {
    lower_case: SmallString,
    capitals: Capitals,
}

impl SmallLanguage {
    /// A tag in lower case, as storage keys have it.
    #[inline]
    pub fn from_lower_case(lower_case: SmallString) -> Self {
        Self {
            lower_case,
            capitals: Capitals::NONE,
        }
    }

    /// The tag as it was written, for output.
    #[inline]
    pub fn text(self) -> SmallString {
        if self.capitals.is_none() {
            self.lower_case
        } else {
            self.respelled()
        }
    }

    /// Not inline, so that the usual tag without capitals is only copied: ORDER BY reads
    /// both terms again for each comparison.
    #[inline(never)]
    fn respelled(self) -> SmallString {
        self.lower_case.with_capitals(self.capitals.places())
    }

    /// The tag in lower case, for storage keys.
    #[inline]
    pub fn lower_case(self) -> SmallString {
        self.lower_case
    }
}

impl TryFrom<Language<&str>> for SmallLanguage {
    type Error = BadSmallStringError;

    #[inline]
    fn try_from(language: Language<&str>) -> Result<Self, BadSmallStringError> {
        let text = SmallString::try_from(language.text())?;
        Ok(match text.lowered() {
            None => Self::from_lower_case(text),
            Some(lower_case) => Self {
                lower_case,
                capitals: Capitals::of(language.text()),
            },
        })
    }
}

impl PartialEq for SmallLanguage {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.lower_case == other.lower_case
    }
}

impl Eq for SmallLanguage {}

impl Hash for SmallLanguage {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.lower_case.hash(state)
    }
}

/// A longer language tag: the dictionary has it in lower case.
#[derive(Debug, Clone, Copy)]
pub struct LongLanguage {
    id: StrHash,
    capitals: Capitals,
}

impl LongLanguage {
    /// A tag in lower case, as storage keys have it.
    #[inline]
    pub fn from_lower_case(id: StrHash) -> Self {
        Self {
            id,
            capitals: Capitals::NONE,
        }
    }

    #[inline]
    pub fn id(&self) -> &StrHash {
        &self.id
    }

    /// The tag as it was written, or `None` when that is `lower_case`.
    pub fn respell(self, lower_case: &str) -> Option<String> {
        (!self.capitals.is_none()).then(|| self.capitals.write(lower_case))
    }
}

impl From<Language<&str>> for LongLanguage {
    fn from(language: Language<&str>) -> Self {
        Self {
            id: StrHash::new(&lower_case(language)),
            capitals: Capitals::of(language.text()),
        }
    }
}

impl PartialEq for LongLanguage {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for LongLanguage {}

impl Hash for LongLanguage {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state)
    }
}

/// An interned triple term: `id` identifies it, and `entry` is its dictionary entry with
/// the language tags as they were written. They are the same without capitals.
#[cfg(feature = "rdf-12")]
#[derive(Debug, Clone, Copy)]
pub struct TripleId {
    id: StrHash,
    entry: StrHash,
}

#[cfg(feature = "rdf-12")]
impl TripleId {
    pub(super) fn new(id: StrHash, entry: StrHash) -> Self {
        Self { id, entry }
    }

    /// A triple term with its tags in lower case, as storage keys have it.
    #[inline]
    pub fn from_lower_case(id: StrHash) -> Self {
        Self::new(id, id)
    }

    #[inline]
    pub fn id(&self) -> &StrHash {
        &self.id
    }

    #[inline]
    pub fn entry(&self) -> &StrHash {
        &self.entry
    }
}

#[cfg(feature = "rdf-12")]
impl PartialEq for TripleId {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

#[cfg(feature = "rdf-12")]
impl Eq for TripleId {}

#[cfg(feature = "rdf-12")]
impl Hash for TripleId {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state)
    }
}

/// What two equal terms may differ in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spelling {
    Language(Capitals),
    #[cfg(feature = "rdf-12")]
    Triple { entry: StrHash, has_capitals: bool },
}

impl Spelling {
    fn has_capitals(self) -> bool {
        match self {
            Self::Language(capitals) => !capitals.is_none(),
            #[cfg(feature = "rdf-12")]
            Self::Triple { has_capitals, .. } => has_capitals,
        }
    }

    #[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
    fn write(self, sink: &mut Vec<u8>) {
        match self {
            Self::Language(capitals) => sink.extend_from_slice(&capitals.0),
            #[cfg(feature = "rdf-12")]
            Self::Triple { entry, .. } => sink.extend_from_slice(&entry.to_be_bytes()),
        }
    }
}

impl EncodedTerm {
    /// The spelling of a term that has a language tag; `None` for all others.
    #[inline]
    fn spelling(&self) -> Option<Spelling> {
        match self {
            Self::SmallSmallLangStringLiteral { language, .. }
            | Self::BigSmallLangStringLiteral { language, .. } => {
                Some(Spelling::Language(language.capitals))
            }
            Self::SmallBigLangStringLiteral { language_id, .. }
            | Self::BigBigLangStringLiteral { language_id, .. } => {
                Some(Spelling::Language(language_id.capitals))
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallSmallDirLangStringLiteral { language, .. }
            | Self::LtrBigSmallDirLangStringLiteral { language, .. }
            | Self::RtlSmallSmallDirLangStringLiteral { language, .. }
            | Self::RtlBigSmallDirLangStringLiteral { language, .. } => {
                Some(Spelling::Language(language.capitals))
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallBigDirLangStringLiteral { language_id, .. }
            | Self::LtrBigBigDirLangStringLiteral { language_id, .. }
            | Self::RtlSmallBigDirLangStringLiteral { language_id, .. }
            | Self::RtlBigBigDirLangStringLiteral { language_id, .. } => {
                Some(Spelling::Language(language_id.capitals))
            }
            #[cfg(feature = "rdf-12")]
            Self::Triple(triple) => Some(Spelling::Triple {
                entry: triple.entry,
                has_capitals: triple.id != triple.entry,
            }),
            _ => None,
        }
    }

    /// Whether an equal term may be spelled differently. Every added statement asks this,
    /// so it looks at the kind of term only.
    #[inline]
    fn has_language(&self) -> bool {
        match self {
            Self::SmallSmallLangStringLiteral { .. }
            | Self::SmallBigLangStringLiteral { .. }
            | Self::BigSmallLangStringLiteral { .. }
            | Self::BigBigLangStringLiteral { .. } => true,
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallSmallDirLangStringLiteral { .. }
            | Self::LtrSmallBigDirLangStringLiteral { .. }
            | Self::LtrBigSmallDirLangStringLiteral { .. }
            | Self::LtrBigBigDirLangStringLiteral { .. }
            | Self::RtlSmallSmallDirLangStringLiteral { .. }
            | Self::RtlSmallBigDirLangStringLiteral { .. }
            | Self::RtlBigSmallDirLangStringLiteral { .. }
            | Self::RtlBigBigDirLangStringLiteral { .. }
            | Self::Triple(_) => true,
            _ => false,
        }
    }

    /// Whether a language tag in this term has a capital.
    pub fn has_capitals(&self) -> bool {
        self.spelling().is_some_and(Spelling::has_capitals)
    }

    #[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
    fn read_spelling(&mut self, input: &mut &[u8]) -> Result<(), CorruptionError> {
        match self {
            Self::SmallSmallLangStringLiteral { language, .. }
            | Self::BigSmallLangStringLiteral { language, .. } => {
                language.capitals = Capitals(take(input)?);
            }
            Self::SmallBigLangStringLiteral { language_id, .. }
            | Self::BigBigLangStringLiteral { language_id, .. } => {
                language_id.capitals = Capitals(take(input)?);
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallSmallDirLangStringLiteral { language, .. }
            | Self::LtrBigSmallDirLangStringLiteral { language, .. }
            | Self::RtlSmallSmallDirLangStringLiteral { language, .. }
            | Self::RtlBigSmallDirLangStringLiteral { language, .. } => {
                language.capitals = Capitals(take(input)?);
            }
            #[cfg(feature = "rdf-12")]
            Self::LtrSmallBigDirLangStringLiteral { language_id, .. }
            | Self::LtrBigBigDirLangStringLiteral { language_id, .. }
            | Self::RtlSmallBigDirLangStringLiteral { language_id, .. }
            | Self::RtlBigBigDirLangStringLiteral { language_id, .. } => {
                language_id.capitals = Capitals(take(input)?);
            }
            #[cfg(feature = "rdf-12")]
            Self::Triple(triple) => triple.entry = StrHash::from_be_bytes(take(input)?),
            _ => (),
        }
        Ok(())
    }
}

#[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], CorruptionError> {
    let (bytes, rest) = input
        .split_first_chunk()
        .ok_or_else(|| CorruptionError::msg("The spelling of a language tag is cut off"))?;
    *input = rest;
    Ok(*bytes)
}

/// The spelling of the three terms of a statement.
///
/// Written, it has a fixed part for each term with a language tag, in the order subject,
/// predicate, object. It is empty when no tag has a capital.
pub trait SpelledTerms {
    fn terms(&self) -> [&EncodedTerm; 3];
    #[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
    fn terms_mut(&mut self) -> [&mut EncodedTerm; 3];

    /// Whether an equal statement may be spelled differently.
    #[inline]
    fn has_language(&self) -> bool {
        // The object first: a tag is hardly ever elsewhere.
        let [subject, predicate, object] = self.terms();
        object.has_language() || subject.has_language() || predicate.has_language()
    }

    /// Whether an equal statement has the same capitals.
    fn same_spelling(&self, other: &Self) -> bool {
        self.terms().map(EncodedTerm::spelling) == other.terms().map(EncodedTerm::spelling)
    }

    #[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
    fn written_spelling(&self) -> Vec<u8> {
        let mut written = Vec::new();
        if self.terms().into_iter().any(EncodedTerm::has_capitals) {
            for spelling in self.terms().into_iter().filter_map(EncodedTerm::spelling) {
                spelling.write(&mut written);
            }
        }
        written
    }

    #[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
    /// Gives these terms, whose tags are in lower case, a written spelling.
    fn read_spelling(&mut self, mut written: &[u8]) -> Result<(), StorageError> {
        if written.is_empty() {
            return Ok(());
        }
        for term in self.terms_mut() {
            term.read_spelling(&mut written)?;
        }
        if !written.is_empty() {
            return Err(CorruptionError::msg("The spelling of a language tag is too long").into());
        }
        Ok(())
    }
}

impl SpelledTerms for EncodedQuad {
    #[inline]
    fn terms(&self) -> [&EncodedTerm; 3] {
        [&self.subject, &self.predicate, &self.object]
    }

    #[cfg(any(feature = "rdf-12", feature = "rocksdb"))]
    fn terms_mut(&mut self) -> [&mut EncodedTerm; 3] {
        [&mut self.subject, &mut self.predicate, &mut self.object]
    }
}

#[cfg(feature = "rdf-12")]
impl SpelledTerms for EncodedTriple {
    #[inline]
    fn terms(&self) -> [&EncodedTerm; 3] {
        [&self.subject, &self.predicate, &self.object]
    }

    fn terms_mut(&mut self) -> [&mut EncodedTerm; 3] {
        [&mut self.subject, &mut self.predicate, &mut self.object]
    }
}

#[cfg(test)]
#[path = "spelling_tests.rs"]
mod tests;
