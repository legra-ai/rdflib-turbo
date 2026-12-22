//! html5rdf's `HTMLInputStream`: code point errors and newline normalisation.

use super::Rejected;

/// Decoded input characters after html5rdf's stream preprocessing.
pub(super) struct InputStream;

impl InputStream {
    /// Rejects what the stream reports as `invalid-codepoint`, and U+0000,
    /// which every tokenizer state reports, then folds CR and CRLF into LF.
    pub(super) fn decode(lexical: &str) -> Result<Vec<char>, Rejected> {
        if lexical.chars().any(Self::is_invalid) {
            return Err(Rejected);
        }
        let mut characters = Vec::with_capacity(lexical.len());
        let mut rest = lexical.chars().peekable();
        while let Some(character) = rest.next() {
            if character == '\r' {
                rest.next_if_eq(&'\n');
                characters.push('\n');
            } else {
                characters.push(character);
            }
        }
        Ok(characters)
    }

    fn is_invalid(character: char) -> bool {
        let code = u32::from(character);
        matches!(code, 0x00..=0x08 | 0x0B | 0x0E..=0x1F | 0x7F..=0x9F | 0xFDD0..=0xFDEF)
            || code & 0xFFFE == 0xFFFE
    }
}
