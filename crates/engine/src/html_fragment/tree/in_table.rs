//! `InTablePhase`, `InCaptionPhase` and `InColumnGroupPhase`.

use super::element::Scope;
use super::{Flow, Phase, Rejected, StartTag, Tree};

impl Tree {
    pub(super) fn table_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "caption" => {
                self.clear_to_table_context();
                self.push_marker();
                self.insert_html(tag);
                self.phase = Phase::InCaption;
            }
            "colgroup" => self.open_column_group(tag),
            "col" => {
                self.open_column_group(&StartTag::implied("colgroup"));
                return Ok(Flow::Reprocess);
            }
            "tbody" | "tfoot" | "thead" => self.open_row_group(tag),
            "td" | "th" | "tr" => {
                self.open_row_group(&StartTag::implied("tbody"));
                return Ok(Flow::Reprocess);
            }
            "style" | "script" => self.head_start(tag),
            // `table`, `html`, `form`, inputs and everything else reach
            // a parse error ("table voodoo" for foster-parented tags).
            _ => return Err(Rejected),
        }
        Ok(Flow::Done)
    }

    pub(super) fn table_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        if name != "table" || !self.in_scope("table", Scope::Table) {
            return Err(Rejected);
        }
        self.generate_implied_end_tags(None);
        if self.current().name != "table" {
            return Err(Rejected);
        }
        self.pop_until_named("table");
        self.reset_insertion_mode();
        Ok(Flow::Done)
    }

    fn clear_to_table_context(&mut self) {
        self.pop_to_named(&["table", "html"]);
    }

    fn open_column_group(&mut self, tag: &StartTag) {
        self.clear_to_table_context();
        self.insert_html(tag);
        self.phase = Phase::InColumnGroup;
    }

    fn open_row_group(&mut self, tag: &StartTag) {
        self.clear_to_table_context();
        self.insert_html(tag);
        self.phase = Phase::InTableBody;
    }

    pub(super) fn caption_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "html" | "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead"
            | "tr" => Err(Rejected),
            _ => self.body_start(tag),
        }
    }

    pub(super) fn caption_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            "caption" => {
                if !self.in_scope("caption", Scope::Table) {
                    return Err(Rejected);
                }
                self.generate_implied_end_tags(None);
                if self.current().name != "caption" {
                    return Err(Rejected);
                }
                self.pop_until_named("caption");
                self.clear_formatting_to_marker();
                self.phase = Phase::InTable;
                Ok(Flow::Done)
            }
            "table" | "body" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th"
            | "thead" | "tr" => Err(Rejected),
            _ => self.body_end(name),
        }
    }

    pub(super) fn column_group_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "html" => Err(Rejected),
            "col" => {
                self.insert_void(tag);
                Ok(Flow::Done)
            }
            _ => {
                self.close_column_group()?;
                Ok(Flow::Reprocess)
            }
        }
    }

    pub(super) fn column_group_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            "colgroup" => {
                self.close_column_group()?;
                Ok(Flow::Done)
            }
            "col" => Err(Rejected),
            _ => {
                self.close_column_group()?;
                Ok(Flow::Reprocess)
            }
        }
    }

    /// `endTagColgroup`: an error when only the root is open.
    pub(super) fn close_column_group(&mut self) -> Result<(), Rejected> {
        if self.current().name == "html" {
            return Err(Rejected);
        }
        self.open.pop();
        self.phase = Phase::InTable;
        Ok(())
    }
}
