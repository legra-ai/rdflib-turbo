use super::*;
use crate::model::{GraphNameRef, LiteralRef, NamedNodeRef, QuadRef};
use std::mem::size_of;

const LONG: &str = "a text of more than fifteen bytes";

fn quad(value: &str, tag: &str) -> EncodedQuad {
    let node = NamedNodeRef::new_unchecked("urn:a");
    QuadRef::new(
        node,
        node,
        LiteralRef::new_language_tagged_literal_unchecked(value, tag),
        GraphNameRef::DefaultGraph,
    )
    .into()
}

#[test]
fn a_term_has_room_for_the_spelling() {
    assert_eq!(size_of::<EncodedTerm>(), 40);
}

#[test]
fn spellings_are_equal_and_come_back() {
    for value in ["x", LONG] {
        for tag in ["en-GB", "zh-Hant-TW", "sr-Latn-RS-x-Private"] {
            let lower = quad(value, &tag.to_ascii_lowercase());
            let spelled = quad(value, tag);
            assert_eq!(lower, spelled);
            assert!(!lower.same_spelling(&spelled));
            assert!(lower.has_language());
            assert_eq!(lower.written_spelling(), b"");
            let mut read = lower.clone();
            read.read_spelling(&spelled.written_spelling()).unwrap();
            assert!(read.same_spelling(&spelled));
        }
    }
}

#[test]
fn short_tags_are_equal_and_hashed_without_case() {
    use std::hash::{BuildHasher, RandomState};
    let state = RandomState::new();
    let small = |tag: &'static str| SmallLanguage::try_from(Language::new(tag)).unwrap();
    // Up to the longest tag that fits, with every byte in use.
    for (tag, other) in [
        ("en", "EN"),
        ("en-GB", "EN-gb"),
        ("zh-Hant-TW", "zh-hant-tw"),
        ("sr-Latn-RS-1994", "SR-LATN-rs-1994"),
    ] {
        assert_eq!(small(tag), small(other));
        assert_eq!(state.hash_one(small(tag)), state.hash_one(small(other)));
        assert_eq!(small(tag).text().as_str(), tag);
    }
    for (tag, other) in [("en", "de"), ("en", "en-gb"), ("a1", "aQ"), ("a-", "aM")] {
        assert_ne!(small(tag), small(other));
    }
}

#[test]
fn every_byte_is_lowered_as_the_standard_library_does() {
    for character in (0..=0x17f).filter_map(char::from_u32) {
        for text in [
            character.to_string(),
            format!("a{character}Z"),
            format!("0123456789abc{character}"),
        ] {
            let lower = text.to_ascii_lowercase();
            let lowered = SmallString::try_from(text.as_str()).unwrap().lowered();
            assert_eq!(
                lowered.as_ref().map(SmallString::as_str),
                (lower != text).then_some(lower.as_str())
            );
        }
    }
}

#[test]
fn a_damaged_spelling_is_an_error() {
    let written = quad("x", "en-GB").written_spelling();
    let mut read = quad("x", "en-gb");
    assert!(read.read_spelling(&written[1..]).is_err());
    assert!(read.read_spelling(&[written, vec![0]].concat()).is_err());
}

#[test]
fn letters_after_the_fifty_sixth_are_in_lower_case() {
    let tag = "Aa-".repeat(20);
    let language = LongLanguage::from(Language::new(tag.as_str()));
    let respelled = language.respell(&tag.to_ascii_lowercase()).unwrap();
    assert_eq!(respelled[..56], tag[..56]);
    assert_eq!(respelled[56..], tag[56..].to_ascii_lowercase());
}
