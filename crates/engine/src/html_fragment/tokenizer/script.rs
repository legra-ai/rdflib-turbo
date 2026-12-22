//! Script data escape states, which decide where `</script>` ends a script.

use super::{Rejected, State, TextState, Tokenizer};

fn ends_script_name(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\u{c}' | ' ' | '/' | '>')
}

impl Tokenizer {
    pub(super) fn script_state(&mut self) -> Result<(), Rejected> {
        let character = self.next();
        match self.state {
            State::ScriptEscapeStart | State::ScriptEscapeStartDash => {
                if character == Some('-') {
                    self.text.push('-');
                    self.state = if self.state == State::ScriptEscapeStart {
                        State::ScriptEscapeStartDash
                    } else {
                        State::ScriptEscapedDashDash
                    };
                } else {
                    self.reconsume(character);
                    self.state = State::Script;
                }
            }
            State::ScriptEscaped | State::ScriptEscapedDash | State::ScriptEscapedDashDash => {
                self.escaped(character);
            }
            State::ScriptDoubleEscapeStart | State::ScriptDoubleEscapeEnd => {
                self.double_escape_boundary(character);
            }
            State::ScriptDoubleEscapedLessThan => {
                if character == Some('/') {
                    self.text.push('/');
                    self.buffer.clear();
                    self.state = State::ScriptDoubleEscapeEnd;
                } else {
                    self.reconsume(character);
                    self.state = State::ScriptDoubleEscaped;
                }
            }
            _ => self.double_escaped(character.ok_or(Rejected)?),
        }
        Ok(())
    }

    fn escaped(&mut self, character: Option<char>) {
        let Some(character) = character else {
            // html5rdf returns to the data state; the tree builder reports EOF.
            self.state = State::Data;
            return;
        };
        match character {
            '-' => {
                self.text.push('-');
                self.state = match self.state {
                    State::ScriptEscaped => State::ScriptEscapedDash,
                    _ => State::ScriptEscapedDashDash,
                };
            }
            '<' => self.state = State::TextLessThan(TextState::ScriptEscaped),
            '>' if self.state == State::ScriptEscapedDashDash => {
                self.text.push('>');
                self.state = State::Script;
            }
            c => {
                self.text.push(c);
                self.state = State::ScriptEscaped;
            }
        }
    }

    fn double_escape_boundary(&mut self, character: Option<char>) {
        match character {
            Some(c) if ends_script_name(c) => {
                self.text.push(c);
                let script = self.buffer.eq_ignore_ascii_case("script");
                let starting = self.state == State::ScriptDoubleEscapeStart;
                self.state = match (starting, script) {
                    (true, true) | (false, false) => State::ScriptDoubleEscaped,
                    (true, false) | (false, true) => State::ScriptEscaped,
                };
            }
            Some(c) if c.is_ascii_alphabetic() => {
                self.text.push(c);
                self.buffer.push(c);
            }
            _ => {
                self.reconsume(character);
                self.state = if self.state == State::ScriptDoubleEscapeStart {
                    State::ScriptEscaped
                } else {
                    State::ScriptDoubleEscaped
                };
            }
        }
    }

    /// The double-escaped states; end of input inside them is an error.
    fn double_escaped(&mut self, character: char) {
        match character {
            '-' => {
                self.text.push('-');
                self.state = match self.state {
                    State::ScriptDoubleEscaped => State::ScriptDoubleEscapedDash,
                    _ => State::ScriptDoubleEscapedDashDash,
                };
            }
            '<' => {
                self.text.push('<');
                self.state = State::ScriptDoubleEscapedLessThan;
            }
            '>' if self.state == State::ScriptDoubleEscapedDashDash => {
                self.text.push('>');
                self.state = State::Script;
            }
            c => {
                self.text.push(c);
                self.state = State::ScriptDoubleEscaped;
            }
        }
    }
}
