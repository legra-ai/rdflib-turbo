//! What the start of an XML document tells about its encoding.

use rdf_xml_codec::CharacterEncoding;

use crate::ParseError;

/// The start of an XML document, as it was stored or sent.
#[derive(Debug, Clone, Copy)]
pub struct XmlStart<'a>(&'a [u8]);

impl<'a> XmlStart<'a> {
    /// The start of `document`, of which this looks at the XML declaration.
    #[must_use]
    pub const fn new(document: &'a [u8]) -> Self {
        Self(document)
    }

    /// The encoding that the XML declaration names. `None` without a name, in
    /// UTF-16 and after a byte order mark, which outranks the name.
    #[must_use]
    pub fn declared_encoding(self) -> Option<&'a str> {
        let end = self
            .0
            .starts_with(b"<?xml")
            .then(|| memchr::memchr(b'>', self.0))??;
        Self::name_in(std::str::from_utf8(&self.0[..end]).ok()?)
    }

    /// Refuses a declaration in which the name of the encoding is no name,
    /// where the name does not count: the codec does not look at it then.
    pub(crate) fn check_ignored_name(self) -> Result<(), ParseError> {
        let unmarked = self.0.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(self.0);
        let place = self.0.len() - unmarked.len();
        match Self::new(unmarked).declared_encoding() {
            Some(name) if !Self::is_encoding_name(name) => Err(ParseError::Syntax(format!(
                "Parser error at line 1, byte {place}: \
                 the XML declaration names no encoding: {name:?}"
            ))),
            _ => Ok(()),
        }
    }

    /// The production `EncName` of XML 1.0.
    fn is_encoding_name(name: &str) -> bool {
        name.starts_with(|first: char| first.is_ascii_alphabetic())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    }

    /// The encoding to read the document in, with the one that the caller
    /// `gave`. `None` leaves it to the codec: that does not take UTF-16 without
    /// a byte order mark from a document that does not name its encoding, or
    /// where the caller gave another one. RDFLib's parser does.
    pub(crate) fn encoding(self, gave: Option<CharacterEncoding>) -> Option<CharacterEncoding> {
        let first = self.0.get(..2).unwrap_or(&[]);
        if first.iter().filter(|byte| **byte == 0).count() != 1 {
            return gave;
        }
        match gave {
            // The names that RDFLib's parser knows itself. For the others it
            // does not look at the document.
            Some(gave) => Some(match gave.name() {
                "UTF-8" | "US-ASCII" | "ISO-8859-1" => CharacterEncoding::UTF_16,
                _ => gave,
            }),
            None => (!self.names_encoding_in_utf_16()).then_some(CharacterEncoding::UTF_16),
        }
    }

    /// Whether a document in UTF-16 has an XML declaration with an encoding.
    fn names_encoding_in_utf_16(self) -> bool {
        // An XML declaration is ASCII: the other byte of each pair is zero.
        let first = usize::from(self.0[0] == 0);
        let characters = self.0.iter().skip(first).step_by(2);
        let declaration: String = characters
            .take_while(|byte| **byte != b'>')
            .map(|byte| char::from(*byte))
            .collect();
        declaration.starts_with("<?xml") && Self::name_in(&declaration).is_some()
    }

    /// The value of `encoding` in an XML declaration without its `>`.
    fn name_in(declaration: &str) -> Option<&str> {
        let mut attributes = declaration
            .strip_prefix("<?xml")
            .filter(|rest| rest.starts_with([' ', '\t', '\r', '\n']))?;
        loop {
            let (name, rest) = attributes.split_once('=')?;
            let rest = rest.trim_ascii_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, rest) = rest[1..].split_once(quote)?;
            if name.trim_ascii() == "encoding" {
                return Some(value);
            }
            attributes = rest;
        }
    }
}
