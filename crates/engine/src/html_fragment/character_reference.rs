//! html5rdf's `consumeEntity`, keeping only its error-free outcomes.

use web_atoms::NAMED_ENTITIES;

use super::Rejected;

/// A character reference after `&`, read from `input` at `at`.
pub(super) struct CharacterReference<'a> {
    input: &'a [char],
    at: usize,
}

impl<'a> CharacterReference<'a> {
    pub(super) fn new(input: &'a [char], at: usize) -> Self {
        Self { input, at }
    }

    /// The replacement text and the position after it. `allowed` is the
    /// attribute value terminator, which leaves the `&` literal.
    pub(super) fn consume(mut self, allowed: Option<char>) -> Result<(String, usize), Rejected> {
        match self.input.get(self.at).copied() {
            None | Some('\t' | '\n' | '\u{c}' | ' ' | '\r' | '<' | '&') => {
                Ok(("&".to_owned(), self.at))
            }
            Some(first) if Some(first) == allowed => Ok(("&".to_owned(), self.at)),
            Some('#') => {
                self.at += 1;
                self.numeric()
            }
            Some(_) => self.named(),
        }
    }

    fn numeric(mut self) -> Result<(String, usize), Rejected> {
        let radix = match self.input.get(self.at) {
            Some('x' | 'X') => {
                self.at += 1;
                16
            }
            _ => 10,
        };
        let mut value: u32 = 0;
        let start = self.at;
        while let Some(digit) = self.input.get(self.at).and_then(|c| c.to_digit(radix)) {
            value = value.saturating_mul(radix).saturating_add(digit);
            self.at += 1;
        }
        // No digits, or no terminating semicolon, is a parse error.
        if self.at == start || self.input.get(self.at) != Some(&';') {
            return Err(Rejected);
        }
        let character = Self::permitted_code_point(value).ok_or(Rejected)?;
        Ok((character.to_string(), self.at + 1))
    }

    /// The code points html5rdf accepts from a numeric reference without error.
    fn permitted_code_point(value: u32) -> Option<char> {
        let reported = matches!(
            value,
            0x00..=0x08 | 0x0B | 0x0D..=0x1F | 0x7F..=0x9F | 0xFDD0..=0xFDEF
        ) || value & 0xFFFE == 0xFFFE;
        if reported {
            return None;
        }
        char::from_u32(value)
    }

    /// The longest entity name prefixing the input; only one ending in `;`
    /// is error-free.
    fn named(self) -> Result<(String, usize), Rejected> {
        let mut name = String::new();
        let mut longest = None;
        for (offset, character) in self.input[self.at..].iter().enumerate() {
            name.push(*character);
            match NAMED_ENTITIES.get(name.as_str()) {
                Some(&(0, _)) => {}
                Some(&code_points) => longest = Some((offset + 1, code_points)),
                None => break,
            }
        }
        let (length, (first, second)) = longest.ok_or(Rejected)?;
        if self.input[self.at + length - 1] != ';' {
            return Err(Rejected);
        }
        let mut text = String::new();
        for code_point in [first, second] {
            if code_point != 0 {
                text.push(char::from_u32(code_point).ok_or(Rejected)?);
            }
        }
        Ok((text, self.at + length))
    }
}
