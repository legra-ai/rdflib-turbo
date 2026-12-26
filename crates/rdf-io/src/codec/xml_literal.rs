//! The text of an XML literal as RDFLib spells it.

const COMMENT: (&str, &str) = ("<!--", "-->");
const INSTRUCTION: (&str, &str) = ("<?", "?>");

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
}

impl XmlLiteralText {
    pub(super) fn rdflib<'a>(&'a mut self, canonical: &'a str) -> &'a str {
        if !canonical.contains('<') && !canonical.contains("&#xD;") {
            return canonical;
        }
        self.text.clear();
        let mut rest = canonical;
        while let Some(at) = rest.find('<') {
            let (text, markup) = rest.split_at(at);
            self.character_data(text);
            rest = Self::after(markup, COMMENT)
                .or_else(|| Self::after(markup, INSTRUCTION))
                .unwrap_or_else(|| self.tag(markup));
        }
        self.character_data(rest);
        &self.text
    }

    /// What follows the comment or instruction that `markup` starts with.
    fn after<'a>(markup: &'a str, (start, end): (&str, &str)) -> Option<&'a str> {
        let (_, rest) = markup.strip_prefix(start)?.split_once(end)?;
        Some(rest)
    }

    fn character_data(&mut self, text: &str) {
        self.replacing(text, "&#xD;", "\r");
    }

    /// Copy the tag that `markup` starts with, and return what follows it.
    fn tag<'a>(&mut self, markup: &'a str) -> &'a str {
        let mut rest = markup;
        while let Some(at) = rest.find(['"', '>']) {
            let (before, found) = rest.split_at(at);
            self.text.push_str(before);
            rest = &found[1..];
            if found.starts_with('>') {
                self.text.push('>');
                return rest;
            }
            let (value, after) = rest.split_once('"').unwrap_or((rest, ""));
            self.attribute_value(value);
            rest = after;
        }
        self.text.push_str(rest);
        ""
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

    fn replacing(&mut self, text: &str, from: &str, to: &str) {
        let mut parts = text.split(from);
        self.text.push_str(parts.next().unwrap_or_default());
        for part in parts {
            self.text.push_str(to);
            self.text.push_str(part);
        }
    }
}
