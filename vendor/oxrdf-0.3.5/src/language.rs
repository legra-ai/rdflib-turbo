//! TURBO-PATCH: the one place that decides when two language tags are equal.
use crate::{Term, TermRef};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

/// The language tag of a literal: it keeps its spelling and compares without case.
///
/// `en-US` and `en-us` are equal, have one hash and one place in an order, as RDFLib
/// and [RDF 1.2](https://www.w3.org/TR/rdf12-concepts/#dfn-literal-term-equality) say.
/// [`Self::as_str`] returns the spelling for output. Never compare that text: this type
/// has no comparison with `str` and doesn't dereference to it, so that nobody does so
/// by accident.
///
/// ```
/// use oxrdf::Language;
///
/// assert_eq!(Language::new("en-US"), Language::new("EN-us"));
/// assert_eq!(Language::new("en-US").as_str(), "en-US");
/// assert!(!Language::new("en-US").same_spelling(Language::new("en-us")));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Language<T = String>(T);

impl<T: AsRef<str>> Language<T> {
    /// The tag `text`, which the caller has validated.
    #[inline]
    pub const fn new(text: T) -> Self {
        Self(text)
    }

    /// The tag as it was written. For output only.
    #[inline]
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }

    /// The same tag, borrowed.
    #[inline]
    pub fn as_ref(&self) -> Language<&str> {
        Language(self.as_str())
    }

    /// The text that the tag was made of.
    #[inline]
    pub fn into_inner(self) -> T {
        self.0
    }

    /// Whether both are written with the same capitals too. Equal tags may differ in this.
    #[inline]
    pub fn same_spelling<U: AsRef<str>>(&self, other: Language<U>) -> bool {
        self.as_str() == other.as_str()
    }

    /// Whether the tag is `range` or starts with it and a hyphen, and `*` accepts all.
    ///
    /// This is the [basic filtering](https://www.rfc-editor.org/rfc/rfc4647#section-3.3.1)
    /// of SPARQL's `langMatches`.
    pub fn matches_range(&self, range: &str) -> bool {
        let tag = self.as_str().as_bytes();
        let range = range.as_bytes();
        range == b"*"
            || tag
                .get(..range.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(range))
                && matches!(tag.get(range.len()), None | Some(b'-'))
    }

    /// The bytes in lower case, eight at a time and filled up with zeros.
    #[inline]
    fn folded_words(&self) -> impl Iterator<Item = u64> + '_ {
        self.as_str().as_bytes().chunks(8).map(|chunk| {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            word.make_ascii_lowercase();
            u64::from_le_bytes(word)
        })
    }

    #[inline]
    fn folded(&self) -> impl Iterator<Item = u8> + '_ {
        self.as_str().bytes().map(|byte| byte.to_ascii_lowercase())
    }
}

impl Language<String> {
    /// Writes the tag in lower case from now on.
    #[inline]
    pub(crate) fn fold(&mut self) {
        self.0.make_ascii_lowercase();
    }
}

impl<'a> Language<&'a str> {
    /// The tag as it was written, for as long as its owner lives. For output only.
    #[inline]
    pub const fn text(self) -> &'a str {
        self.0
    }
}

impl<T: AsRef<str>, U: AsRef<str>> PartialEq<Language<U>> for Language<T> {
    #[inline]
    fn eq(&self, other: &Language<U>) -> bool {
        self.as_str().eq_ignore_ascii_case(other.as_str())
    }
}

impl<T: AsRef<str>> Eq for Language<T> {}

impl<T: AsRef<str>> Hash for Language<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        for word in self.folded_words() {
            state.write_u64(word);
        }
        state.write_usize(self.as_str().len());
    }
}

impl<T: AsRef<str>> PartialOrd for Language<T> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<T: AsRef<str>> Ord for Language<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.folded().cmp(other.folded())
    }
}

impl<T: AsRef<str>> fmt::Display for Language<T> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TermRef<'_> {
    /// Whether an equal term writes its language tag with the same capitals.
    pub fn same_spelling(&self, other: TermRef<'_>) -> bool {
        match (self, other) {
            (Self::Literal(left), TermRef::Literal(right)) => left.language() == right.language(),
            #[cfg(feature = "rdf-12")]
            (Self::Triple(left), TermRef::Triple(right)) => {
                left.object.as_ref().same_spelling(right.object.as_ref())
            }
            _ => true,
        }
    }
}

/// A term as a key for its text: equal only when the language tags are spelled alike.
///
/// Use it for a cache of something that is made from the text of a term. A plain term as
/// key would return the text of the first spelling for all.
#[derive(Debug, Clone, Copy)]
pub struct SpelledTerm<T>(pub T);

/// An owned or a borrowed term.
pub trait AnyTerm: Eq {
    fn borrowed(&self) -> TermRef<'_>;
}

impl AnyTerm for Term {
    #[inline]
    fn borrowed(&self) -> TermRef<'_> {
        self.as_ref()
    }
}

impl AnyTerm for TermRef<'_> {
    #[inline]
    fn borrowed(&self) -> TermRef<'_> {
        *self
    }
}

impl<T: AnyTerm> PartialEq for SpelledTerm<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && self.0.borrowed().same_spelling(other.0.borrowed())
    }
}

impl<T: AnyTerm> Eq for SpelledTerm<T> {}

impl<T: Hash> Hash for SpelledTerm<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, RandomState};

    #[test]
    fn spellings_of_one_tag_are_equal_in_every_way() {
        let state = RandomState::new();
        for (left, right) in [("en-US", "EN-us"), ("zh-Hant-TW", "zh-hant-tw"), ("x-A", "X-a")] {
            let (left, right) = (Language::new(left), Language::new(right));
            assert_eq!(left, right);
            assert_eq!(left.cmp(&right), Ordering::Equal);
            assert_eq!(state.hash_one(left), state.hash_one(right));
            assert!(!left.same_spelling(right));
            assert!(left.same_spelling(left));
        }
    }

    #[test]
    fn different_tags_stay_different() {
        for (left, right) in [("en", "en-US"), ("en-US", "en-GB"), ("de", "nl")] {
            let (left, right) = (Language::new(left), Language::new(right));
            assert_ne!(left, right);
            assert_ne!(left.cmp(&right), Ordering::Equal);
        }
    }

    #[test]
    fn ranges_match_whole_subtags_without_case() {
        for (tag, range, expected) in [
            ("en-US", "EN", true),
            ("en-US", "en-us", true),
            ("en-US", "*", true),
            ("eng", "en", false),
            ("en", "en-US", false),
            ("en-US", "en-", false),
            ("en", "", false),
        ] {
            assert_eq!(Language::new(tag).matches_range(range), expected, "{tag} {range}");
        }
    }
}
