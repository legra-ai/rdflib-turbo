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

    /// Whether the texts are the same. A sort asks this for each pair of texts, so the
    /// usual lengths need no call: the first and the last bytes together are all bytes.
    #[inline]
    fn has_text_of(&self, other: &Self) -> bool {
        let (left, right) = (self.as_str().as_bytes(), other.as_str().as_bytes());
        left.len() == right.len()
            && match left.len() {
                2..=4 => {
                    left.first_chunk::<2>() == right.first_chunk()
                        && left.last_chunk::<2>() == right.last_chunk()
                }
                5..=8 => {
                    left.first_chunk::<4>() == right.first_chunk()
                        && left.last_chunk::<4>() == right.last_chunk()
                }
                _ => left == right,
            }
    }

    /// The order of the texts in lower case. Only bytes that differ need folding.
    #[inline(never)]
    fn cmp_folded(&self, other: &Self) -> Ordering {
        let (left, right) = (self.as_str().as_bytes(), other.as_str().as_bytes());
        for (left, right) in left.iter().zip(right) {
            if left != right {
                let order = left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase());
                if order.is_ne() {
                    return order;
                }
            }
        }
        left.len().cmp(&right.len())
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
        // The tags that meet in a sort are mostly the same.
        if self.has_text_of(other) {
            Ordering::Equal
        } else {
            self.cmp_folded(other)
        }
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

    /// Whether its language tag has capitals. Equal terms without them have one text.
    pub fn has_language_capitals(&self) -> bool {
        match self {
            Self::Literal(literal) => literal
                .language()
                .is_some_and(|tag| tag.bytes().any(|byte| byte.is_ascii_uppercase())),
            #[cfg(feature = "rdf-12")]
            Self::Triple(triple) => triple.object.as_ref().has_language_capitals(),
            _ => false,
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

    /// Tags of 1 to 12 bytes of a small alphabet, so that many are equal or a prefix.
    fn random_tags(count: usize) -> Vec<String> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |limit: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % limit
        };
        (0..count)
            .map(|_| {
                let length = if next(2) == 0 { 2 } else { 1 + next(12) };
                (0..length)
                    .map(|_| char::from(b"aAbBzZ-19"[next(9) as usize]))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn tags_have_the_total_order_of_their_lower_case() {
        let tags = random_tags(2_000);
        for (left, right) in tags.iter().zip(tags.iter().skip(1)).chain(
            tags[..300]
                .iter()
                .flat_map(|left| tags[..300].iter().map(move |right| (left, right))),
        ) {
            let expected = left
                .to_ascii_lowercase()
                .cmp(&right.to_ascii_lowercase());
            let (left, right) = (Language::new(left), Language::new(right));
            assert_eq!(left.cmp(&right), expected, "{left} {right}");
            assert_eq!(right.cmp(&left), expected.reverse(), "{left} {right}");
            assert_eq!(left == right, expected.is_eq(), "{left} {right}");
        }
        let some = &tags[..80];
        for (a, b, c) in some.iter().flat_map(|a| {
            some.iter()
                .flat_map(move |b| some.iter().map(move |c| (a, b, c)))
        }) {
            let (a, b, c) = (Language::new(a), Language::new(b), Language::new(c));
            assert!(a > b || b > c || a <= c, "{a} {b} {c}");
        }
    }

    #[test]
    fn spellings_of_one_tag_stay_together_in_a_sort() {
        let mut tags: Vec<_> = random_tags(2_000).into_iter().map(Language::new).collect();
        tags.sort();
        let mut seen = std::collections::HashSet::new();
        for run in tags.chunk_by(|left, right| left == right) {
            assert!(seen.insert(run[0].as_str().to_ascii_lowercase()));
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
