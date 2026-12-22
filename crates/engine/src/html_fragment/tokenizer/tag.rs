//! Tag and attribute states.

use super::super::tree::StartTag;
use super::{Quote, Rejected, State, Tokenizer};

/// The tag being tokenized, with html5rdf's attribute list.
#[derive(Default)]
pub(super) struct TagBuilder {
    end: bool,
    name: String,
    self_closing: bool,
    attributes: Vec<(String, String)>,
}

impl TagBuilder {
    fn start_tag(first: char) -> Self {
        Self {
            name: first.to_string(),
            ..Self::default()
        }
    }

    pub(super) fn end_tag(name: &str) -> Self {
        Self {
            end: true,
            name: name.to_owned(),
            ..Self::default()
        }
    }

    fn begin_attribute(&mut self, first: char) {
        self.attributes.push((first.to_string(), String::new()));
    }

    fn push_name(&mut self, character: char) {
        if let Some((name, _)) = self.attributes.last_mut() {
            name.push(character);
        }
    }

    fn push_value(&mut self, text: &str) {
        if let Some((_, value)) = self.attributes.last_mut() {
            value.push_str(text);
        }
    }

    /// Lower-cases the finished attribute name; a duplicate is an error.
    fn finish_name(&mut self) -> Result<(), Rejected> {
        let Some(((name, _), earlier)) = self.attributes.split_last_mut() else {
            return Ok(());
        };
        name.make_ascii_lowercase();
        if earlier.iter().any(|(other, _)| other == name) {
            return Err(Rejected);
        }
        Ok(())
    }

    /// Lower-cases the tag name; attributes or `/` on an end tag are errors.
    fn finish(mut self) -> Result<Self, Rejected> {
        self.name.make_ascii_lowercase();
        if self.end && (self.self_closing || !self.attributes.is_empty()) {
            return Err(Rejected);
        }
        Ok(self)
    }
}

fn is_space(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\u{c}' | ' ')
}

impl Tokenizer {
    pub(super) fn emit_tag(&mut self) -> Result<(), Rejected> {
        let tag = std::mem::take(&mut self.tag).finish()?;
        self.prepare_token()?;
        if tag.end {
            return self.tree.end_tag(&tag.name);
        }
        self.last_start_tag = Some(tag.name.clone());
        let start = StartTag::new(tag.name, tag.attributes, tag.self_closing);
        let switch = self.tree.start_tag(start)?;
        self.apply(switch);
        Ok(())
    }

    pub(super) fn tag_state(&mut self) -> Result<(), Rejected> {
        let character = self.next();
        match (self.state, character) {
            (_, None) => return Err(Rejected),
            (State::TagOpen, Some('!')) => self.state = State::MarkupDeclarationOpen,
            (State::TagOpen, Some('/')) => self.state = State::EndTagOpen,
            (State::TagOpen, Some(c)) if c.is_ascii_alphabetic() => {
                self.tag = TagBuilder::start_tag(c);
                self.state = State::TagName;
            }
            (State::EndTagOpen, Some(c)) if c.is_ascii_alphabetic() => {
                self.tag = TagBuilder::end_tag(&c.to_string());
                self.state = State::TagName;
            }
            (State::TagOpen | State::EndTagOpen, _) => return Err(Rejected),
            (State::TagName, Some(c)) => self.tag_name(c)?,
            (State::BeforeAttributeName | State::AfterAttributeName, Some(c)) => {
                self.between_attributes(c)?;
            }
            (State::AttributeName, Some(c)) => self.attribute_name(c)?,
            (State::BeforeAttributeValue, Some(c)) => self.before_attribute_value(c)?,
            (State::AttributeValue(quote), Some(c)) => self.quoted_value(quote, c)?,
            (State::AttributeValueUnquoted, Some(c)) => self.unquoted_value(c)?,
            (State::AfterAttributeValue, Some(c)) if is_space(c) => {
                self.state = State::BeforeAttributeName;
            }
            (State::AfterAttributeValue, Some('/')) => self.state = State::SelfClosingStartTag,
            (State::AfterAttributeValue | State::SelfClosingStartTag, Some('>')) => {
                self.tag.self_closing = self.state == State::SelfClosingStartTag;
                self.emit_tag()?;
            }
            _ => return Err(Rejected),
        }
        Ok(())
    }

    fn tag_name(&mut self, character: char) -> Result<(), Rejected> {
        match character {
            c if is_space(c) => self.state = State::BeforeAttributeName,
            '>' => self.emit_tag()?,
            '/' => self.state = State::SelfClosingStartTag,
            c => self.tag.name.push(c),
        }
        Ok(())
    }

    /// The before- and after-attribute-name states.
    fn between_attributes(&mut self, character: char) -> Result<(), Rejected> {
        match character {
            c if is_space(c) => {}
            '>' => self.emit_tag()?,
            '/' => self.state = State::SelfClosingStartTag,
            '=' if self.state == State::AfterAttributeName => {
                self.state = State::BeforeAttributeValue;
            }
            '\'' | '"' | '=' | '<' => return Err(Rejected),
            c => {
                self.tag.begin_attribute(c);
                self.state = State::AttributeName;
            }
        }
        Ok(())
    }

    fn attribute_name(&mut self, character: char) -> Result<(), Rejected> {
        let next = match character {
            '=' => State::BeforeAttributeValue,
            '>' => State::Data,
            c if is_space(c) => State::AfterAttributeName,
            '/' => State::SelfClosingStartTag,
            '\'' | '"' | '<' => return Err(Rejected),
            c => {
                self.tag.push_name(c);
                return Ok(());
            }
        };
        self.tag.finish_name()?;
        self.state = next;
        if character == '>' {
            self.emit_tag()?;
        }
        Ok(())
    }

    fn before_attribute_value(&mut self, character: char) -> Result<(), Rejected> {
        match character {
            c if is_space(c) => {}
            '"' => self.state = State::AttributeValue(Quote::Double),
            '\'' => self.state = State::AttributeValue(Quote::Single),
            '&' => {
                self.reconsume(Some(character));
                self.state = State::AttributeValueUnquoted;
            }
            '>' | '=' | '<' | '`' => return Err(Rejected),
            c => {
                self.tag.push_value(&c.to_string());
                self.state = State::AttributeValueUnquoted;
            }
        }
        Ok(())
    }

    fn quoted_value(&mut self, quote: Quote, character: char) -> Result<(), Rejected> {
        let terminator = match quote {
            Quote::Double => '"',
            Quote::Single => '\'',
        };
        match character {
            c if c == terminator => self.state = State::AfterAttributeValue,
            '&' => {
                let text = self.character_reference(Some(terminator))?;
                self.tag.push_value(&text);
            }
            c => self.tag.push_value(&c.to_string()),
        }
        Ok(())
    }

    fn unquoted_value(&mut self, character: char) -> Result<(), Rejected> {
        match character {
            c if is_space(c) => self.state = State::BeforeAttributeName,
            '&' => {
                let text = self.character_reference(Some('>'))?;
                self.tag.push_value(&text);
            }
            '>' => self.emit_tag()?,
            '"' | '\'' | '=' | '<' | '`' => return Err(Rejected),
            c => self.tag.push_value(&c.to_string()),
        }
        Ok(())
    }
}
