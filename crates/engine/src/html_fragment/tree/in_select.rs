//! `InSelectPhase` and `InSelectInTablePhase`.

use super::element::Scope;
use super::{Flow, Rejected, StartTag, Tree};

const TABLE_PARTS: [&str; 8] = [
    "caption", "table", "tbody", "tfoot", "thead", "tr", "td", "th",
];

impl Tree {
    pub(super) fn select_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "option" => {
                self.pop_current_named("option");
                self.insert_html(tag);
            }
            "optgroup" => {
                self.pop_current_named("option");
                self.pop_current_named("optgroup");
                self.insert_html(tag);
            }
            "script" => self.head_start(tag),
            // `html`, `select`, `input`, `keygen`, `textarea` and every other
            // start tag is a parse error in a select.
            _ => return Err(Rejected),
        }
        Ok(Flow::Done)
    }

    pub(super) fn select_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            "option" => {
                if !self.pop_current_named("option") {
                    return Err(Rejected);
                }
            }
            "optgroup" => {
                let below = self.open.len().checked_sub(2).map(|index| self.open[index]);
                if self.current().name == "option"
                    && below.is_some_and(|id| self.element(id).name == "optgroup")
                {
                    self.open.pop();
                }
                if !self.pop_current_named("optgroup") {
                    return Err(Rejected);
                }
            }
            "select" => {
                if !self.in_scope("select", Scope::Select) {
                    return Err(Rejected);
                }
                self.pop_until_named("select");
                self.reset_insertion_mode();
            }
            _ => return Err(Rejected),
        }
        Ok(Flow::Done)
    }

    pub(super) fn select_in_table_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        if TABLE_PARTS.contains(&tag.name.as_str()) {
            return Err(Rejected);
        }
        self.select_start(tag)
    }

    pub(super) fn select_in_table_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        if TABLE_PARTS.contains(&name) {
            return Err(Rejected);
        }
        self.select_end(name)
    }

    /// Pops the current node when it is named `name`.
    fn pop_current_named(&mut self, name: &str) -> bool {
        let matches = self.current().name == name;
        if matches {
            self.open.pop();
        }
        matches
    }
}
