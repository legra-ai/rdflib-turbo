//! html5rdf's `HTMLTokenizer`, restricted to its error-free transitions.
//!
//! Every transition where html5rdf queues a `ParseError` token returns
//! [`Rejected`] instead, because strict parsing raises it. Tokens go straight
//! to the [`Tree`], which switches text states as html5rdf's parser does.

mod markup;
mod script;
mod tag;

use self::tag::TagBuilder;
use super::Rejected;
use super::character_reference::CharacterReference;
use super::tree::{TokenizerSwitch, Tree};

/// The text state an end tag candidate returns to when it is not one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TextState {
    Rcdata,
    Rawtext,
    Script,
    ScriptEscaped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    Double,
    Single,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Data,
    Rcdata,
    Rawtext,
    Plaintext,
    Script,
    ScriptEscapeStart,
    ScriptEscapeStartDash,
    ScriptEscaped,
    ScriptEscapedDash,
    ScriptEscapedDashDash,
    ScriptDoubleEscapeStart,
    ScriptDoubleEscaped,
    ScriptDoubleEscapedDash,
    ScriptDoubleEscapedDashDash,
    ScriptDoubleEscapedLessThan,
    ScriptDoubleEscapeEnd,
    TextLessThan(TextState),
    TextEndTagOpen(TextState),
    TextEndTagName(TextState),
    TagOpen,
    EndTagOpen,
    TagName,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    AttributeValue(Quote),
    AttributeValueUnquoted,
    AfterAttributeValue,
    SelfClosingStartTag,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentEndDash,
    CommentEnd,
}

impl TextState {
    fn state(self) -> State {
        match self {
            Self::Rcdata => State::Rcdata,
            Self::Rawtext => State::Rawtext,
            Self::Script => State::Script,
            Self::ScriptEscaped => State::ScriptEscaped,
        }
    }
}

/// Tokenizes decoded input into a tree until the end or the first error.
pub(super) struct Tokenizer {
    input: Vec<char>,
    at: usize,
    state: State,
    tree: Tree,
    text: String,
    tag: TagBuilder,
    last_start_tag: Option<String>,
    buffer: String,
}

impl Tokenizer {
    pub(super) fn new(input: Vec<char>) -> Self {
        Self {
            input,
            at: 0,
            state: State::Data,
            tree: Tree::fragment(),
            text: String::new(),
            tag: TagBuilder::default(),
            last_start_tag: None,
            buffer: String::new(),
        }
    }

    pub(super) fn run(mut self) -> Result<(), Rejected> {
        while self.step()? {}
        self.flush_text()?;
        self.tree.end_of_input()
    }

    fn step(&mut self) -> Result<bool, Rejected> {
        match self.state {
            State::Data | State::Rcdata | State::Rawtext | State::Plaintext | State::Script => {
                return self.text_state();
            }
            State::TextLessThan(kind) => self.text_less_than(kind),
            State::TextEndTagOpen(kind) => self.text_end_tag_open(kind),
            State::TextEndTagName(kind) => self.text_end_tag_name(kind)?,
            State::TagOpen
            | State::EndTagOpen
            | State::TagName
            | State::BeforeAttributeName
            | State::AttributeName
            | State::AfterAttributeName
            | State::BeforeAttributeValue
            | State::AttributeValue(_)
            | State::AttributeValueUnquoted
            | State::AfterAttributeValue
            | State::SelfClosingStartTag => self.tag_state()?,
            State::MarkupDeclarationOpen
            | State::CommentStart
            | State::CommentStartDash
            | State::Comment
            | State::CommentEndDash
            | State::CommentEnd => self.markup_state()?,
            _ => self.script_state()?,
        }
        Ok(true)
    }

    fn next(&mut self) -> Option<char> {
        let character = self.input.get(self.at).copied();
        self.at += usize::from(character.is_some());
        character
    }

    fn reconsume(&mut self, character: Option<char>) {
        self.at -= usize::from(character.is_some());
    }

    fn text_state(&mut self) -> Result<bool, Rejected> {
        let Some(character) = self.next() else {
            return Ok(false);
        };
        match (self.state, character) {
            (State::Data | State::Rcdata, '&') => {
                let text = self.character_reference(None)?;
                self.text.push_str(&text);
            }
            (State::Data, '<') => self.state = State::TagOpen,
            (State::Rcdata, '<') => self.state = State::TextLessThan(TextState::Rcdata),
            (State::Rawtext, '<') => self.state = State::TextLessThan(TextState::Rawtext),
            (State::Script, '<') => self.state = State::TextLessThan(TextState::Script),
            (_, character) => self.text.push(character),
        }
        Ok(true)
    }

    /// Consumes a character reference after `&` and returns its text.
    fn character_reference(&mut self, allowed: Option<char>) -> Result<String, Rejected> {
        let (text, at) = CharacterReference::new(&self.input, self.at).consume(allowed)?;
        self.at = at;
        Ok(text)
    }

    fn text_less_than(&mut self, kind: TextState) {
        let character = self.next();
        match (kind, character) {
            (_, Some('/')) => {
                self.buffer.clear();
                self.state = State::TextEndTagOpen(kind);
            }
            (TextState::Script, Some('!')) => {
                self.text.push_str("<!");
                self.state = State::ScriptEscapeStart;
            }
            (TextState::ScriptEscaped, Some(letter)) if letter.is_ascii_alphabetic() => {
                self.text.push('<');
                self.text.push(letter);
                self.buffer.clear();
                self.buffer.push(letter);
                self.state = State::ScriptDoubleEscapeStart;
            }
            _ => {
                self.text.push('<');
                self.reconsume(character);
                self.state = kind.state();
            }
        }
    }

    fn text_end_tag_open(&mut self, kind: TextState) {
        let character = self.next();
        if let Some(letter) = character.filter(char::is_ascii_alphabetic) {
            self.buffer.push(letter);
            self.state = State::TextEndTagName(kind);
        } else {
            self.text.push_str("</");
            self.reconsume(character);
            self.state = kind.state();
        }
    }

    fn text_end_tag_name(&mut self, kind: TextState) -> Result<(), Rejected> {
        let appropriate = self
            .last_start_tag
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(&self.buffer));
        let character = self.next();
        match character {
            Some('\t' | '\n' | '\u{c}' | ' ') if appropriate => {
                self.tag = TagBuilder::end_tag(&self.buffer);
                self.state = State::BeforeAttributeName;
            }
            Some('/') if appropriate => {
                self.tag = TagBuilder::end_tag(&self.buffer);
                self.state = State::SelfClosingStartTag;
            }
            Some('>') if appropriate => {
                self.tag = TagBuilder::end_tag(&self.buffer);
                self.emit_tag()?;
            }
            Some(letter) if letter.is_ascii_alphabetic() => self.buffer.push(letter),
            _ => {
                self.text.push_str("</");
                self.text.push_str(&self.buffer);
                self.reconsume(character);
                self.state = kind.state();
            }
        }
        Ok(())
    }

    fn flush_text(&mut self) -> Result<(), Rejected> {
        if self.text.is_empty() {
            return Ok(());
        }
        let text = std::mem::take(&mut self.text);
        self.tree.characters(&text)
    }

    /// Before a tag or comment, pending characters reach the tree first;
    /// the tokenizer then returns to the data state.
    fn prepare_token(&mut self) -> Result<(), Rejected> {
        self.flush_text()?;
        self.state = State::Data;
        Ok(())
    }

    fn apply(&mut self, switch: Option<TokenizerSwitch>) {
        if let Some(switch) = switch {
            self.state = match switch {
                TokenizerSwitch::Rcdata => State::Rcdata,
                TokenizerSwitch::Rawtext => State::Rawtext,
                TokenizerSwitch::Script => State::Script,
                TokenizerSwitch::Plaintext => State::Plaintext,
            };
        }
    }
}
