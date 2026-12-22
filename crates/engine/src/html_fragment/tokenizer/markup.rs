//! Markup declarations: comments and CDATA sections.
//!
//! A DOCTYPE token is always a parse error inside a fragment, and every bogus
//! comment starts with a tokenizer error, so both reject immediately.

use super::{Rejected, State, Tokenizer};

const CDATA_OPEN: [char; 7] = ['[', 'C', 'D', 'A', 'T', 'A', '['];
const CDATA_CLOSE: [char; 3] = [']', ']', '>'];

impl Tokenizer {
    pub(super) fn markup_state(&mut self) -> Result<(), Rejected> {
        if self.state == State::MarkupDeclarationOpen {
            return self.markup_declaration_open();
        }
        let character = self.next().ok_or(Rejected)?;
        match (self.state, character) {
            (State::CommentStart, '-') => self.state = State::CommentStartDash,
            (State::CommentStartDash | State::CommentEndDash, '-') => {
                self.state = State::CommentEnd;
            }
            (State::Comment, '-') => self.state = State::CommentEndDash,
            (State::CommentStart | State::CommentStartDash, '>') => return Err(Rejected),
            (State::CommentEnd, '>') => {
                self.prepare_token()?;
                self.tree.comment()?;
            }
            // `--` followed by anything but `>` is an html5rdf error.
            (State::CommentEnd, _) => return Err(Rejected),
            // Comment text never decides an error.
            (_, _) => self.state = State::Comment,
        }
        Ok(())
    }

    fn markup_declaration_open(&mut self) -> Result<(), Rejected> {
        let rest = &self.input[self.at..];
        if rest.starts_with(&['-', '-']) {
            self.at += 2;
            self.state = State::CommentStart;
            return Ok(());
        }
        // html5rdf checks the namespace of the current node.
        if rest.starts_with(&CDATA_OPEN) && self.tree.current_node_is_foreign() {
            self.at += CDATA_OPEN.len();
            self.cdata_section();
            return Ok(());
        }
        Err(Rejected)
    }

    /// Text up to the first `]]>`, or to the end of input without error.
    fn cdata_section(&mut self) {
        let rest = &self.input[self.at..];
        let end = rest
            .windows(CDATA_CLOSE.len())
            .position(|window| window == CDATA_CLOSE);
        let length = end.unwrap_or(rest.len());
        self.text.extend(&rest[..length]);
        self.at += end.map_or(length, |length| length + CDATA_CLOSE.len());
        self.state = State::Data;
    }
}
