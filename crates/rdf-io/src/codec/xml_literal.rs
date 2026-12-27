//! The text of an XML literal as RDFLib spells it.

use memchr::{memchr, memchr2};

const COMMENT_END: &str = "-->";
const INSTRUCTION_END: &str = "?>";
const CARRIAGE_RETURN: &str = "&#xD;";

/// Turns the codec's text of an `rdf:parseType="Literal"` into RDFLib's.
///
/// The codec writes canonical XML with comments. RDFLib leaves out comments
/// and processing instructions, keeps a carriage return in text, and spells
/// attribute values as Python's `quoteattr` does.
///
/// The codec wrote the text, so its form is fixed: every `<` starts a tag, a
/// comment or an instruction, and every attribute value is in double quotes.
#[derive(Default)]
pub(super) struct XmlLiteralText {
    // bounded: the text of one literal of the document in memory.
    text: String,
    /// How much of the codec's text is already in `text`.
    copied: usize,
}

impl XmlLiteralText {
    /// Borrows the codec's text unless something in it has to change.
    pub(super) fn rdflib<'a>(&'a mut self, canonical: &'a str) -> &'a str {
        self.text.clear();
        self.copied = 0;
        let mut at = 0;
        while let Some(skipped) = memchr2(b'<', b'&', &canonical.as_bytes()[at..]) {
            let found = at + skipped;
            let rest = &canonical[found..];
            at = if rest.starts_with('&') {
                self.reference(canonical, found)
            } else if let Some(length) = Self::left_out(rest) {
                self.replace(canonical, found, length, "")
            } else {
                self.tag(canonical, found)
            };
        }
        if self.copied == 0 {
            return canonical;
        }
        self.text.push_str(&canonical[self.copied..]);
        &self.text
    }

    /// The length of the comment or instruction that `markup` starts with.
    fn left_out(markup: &str) -> Option<usize> {
        let end = match markup.as_bytes().get(1)? {
            b'!' => COMMENT_END,
            b'?' => INSTRUCTION_END,
            _ => return None,
        };
        Some(markup.find(end)? + end.len())
    }

    /// Put `spelled` in place of `length` bytes, and return where they end.
    fn replace(&mut self, canonical: &str, at: usize, length: usize, spelled: &str) -> usize {
        self.text.push_str(&canonical[self.copied..at]);
        self.text.push_str(spelled);
        self.copied = at + length;
        self.copied
    }

    fn reference(&mut self, canonical: &str, at: usize) -> usize {
        if canonical[at..].starts_with(CARRIAGE_RETURN) {
            self.replace(canonical, at, CARRIAGE_RETURN.len(), "\r")
        } else {
            at + 1
        }
    }

    /// Spell the attributes of the tag at `start`, and return where it ends.
    fn tag(&mut self, canonical: &str, start: usize) -> usize {
        let bytes = canonical.as_bytes();
        let mut from = start;
        while let Some(skipped) = memchr2(b'"', b'>', &bytes[from..]) {
            let at = from + skipped;
            from = at + 1;
            if bytes[at] == b'>' {
                return from;
            }
            let end = memchr(b'"', &bytes[from..]).map_or(bytes.len(), |length| from + length);
            let value = &canonical[from..end];
            if memchr2(b'&', b'>', value.as_bytes()).is_some() {
                self.replace(canonical, at, end + 1 - at, "");
                self.attribute_value(value);
            }
            from = end + 1;
        }
        canonical.len()
    }

    fn attribute_value(&mut self, value: &str) {
        // A double quote stays as it is if single quotes can go around it.
        let single = value.contains("&quot;") && !value.contains('\'');
        let quote = if single { '\'' } else { '"' };
        self.text.push(quote);
        let mut rest = value;
        while let Some(at) = rest.find(['&', '>']) {
            let (before, found) = rest.split_at(at);
            self.text.push_str(before);
            let (source, spelled) = match found {
                _ if found.starts_with('>') => (">", "&gt;"),
                _ if found.starts_with("&#x9;") => ("&#x9;", "&#9;"),
                _ if found.starts_with("&#xA;") => ("&#xA;", "&#10;"),
                _ if found.starts_with("&#xD;") => ("&#xD;", "&#13;"),
                _ if single && found.starts_with("&quot;") => ("&quot;", "\""),
                _ => ("&", "&"),
            };
            self.text.push_str(spelled);
            rest = &found[source.len()..];
        }
        self.text.push_str(rest);
        self.text.push(quote);
    }
}
