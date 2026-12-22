//! `InTableBodyPhase`, `InRowPhase` and `InCellPhase`.

use super::element::Scope;
use super::{Flow, Phase, Rejected, StartTag, Tree};

const ROW_GROUPS: [&str; 3] = ["tbody", "thead", "tfoot"];

impl Tree {
    pub(super) fn table_body_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "html" | "td" | "th" => Err(Rejected),
            "tr" => {
                self.pop_to_named(&["tbody", "tfoot", "thead", "html"]);
                self.insert_html(tag);
                self.phase = Phase::InRow;
                Ok(Flow::Done)
            }
            "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" => {
                self.close_open_row_group()
            }
            _ => self.table_start(tag),
        }
    }

    pub(super) fn table_body_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            "tbody" | "tfoot" | "thead" => {
                self.end_row_group(name)?;
                Ok(Flow::Done)
            }
            "table" => self.close_open_row_group(),
            "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr" => Err(Rejected),
            _ => self.table_end(name),
        }
    }

    /// Ends whichever row group is open and reprocesses the token.
    fn close_open_row_group(&mut self) -> Result<Flow, Rejected> {
        if !ROW_GROUPS
            .iter()
            .any(|name| self.in_scope(name, Scope::Table))
        {
            return Err(Rejected);
        }
        self.pop_to_named(&["tbody", "tfoot", "thead", "html"]);
        let name = self.current().name.clone();
        self.end_row_group(&name)?;
        Ok(Flow::Reprocess)
    }

    fn end_row_group(&mut self, name: &str) -> Result<(), Rejected> {
        if !self.in_scope(name, Scope::Table) {
            return Err(Rejected);
        }
        self.pop_to_named(&["tbody", "tfoot", "thead", "html"]);
        self.open.pop();
        self.phase = Phase::InTable;
        Ok(())
    }

    pub(super) fn row_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "html" => Err(Rejected),
            "td" | "th" => {
                self.clear_to_row_context()?;
                self.insert_html(tag);
                self.phase = Phase::InCell;
                self.push_marker();
                Ok(Flow::Done)
            }
            "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr" => {
                self.end_row()?;
                Ok(Flow::Reprocess)
            }
            _ => self.table_start(tag),
        }
    }

    pub(super) fn row_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            "tr" => {
                self.end_row()?;
                Ok(Flow::Done)
            }
            "table" => {
                self.end_row()?;
                Ok(Flow::Reprocess)
            }
            "tbody" | "tfoot" | "thead" => {
                if !self.in_scope(name, Scope::Table) {
                    return Err(Rejected);
                }
                self.end_row()?;
                Ok(Flow::Reprocess)
            }
            "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" => Err(Rejected),
            _ => self.table_end(name),
        }
    }

    /// `endTagTr`; an error without a `tr` in table scope.
    fn end_row(&mut self) -> Result<(), Rejected> {
        if !self.in_scope("tr", Scope::Table) {
            return Err(Rejected);
        }
        self.clear_to_row_context()?;
        self.open.pop();
        self.phase = Phase::InTableBody;
        Ok(())
    }

    /// `clearStackToTableRowContext` reports every element it pops.
    fn clear_to_row_context(&self) -> Result<(), Rejected> {
        if matches!(self.current().name.as_str(), "tr" | "html") {
            Ok(())
        } else {
            Err(Rejected)
        }
    }

    pub(super) fn cell_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "html" => Err(Rejected),
            "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => {
                self.close_cell()?;
                Ok(Flow::Reprocess)
            }
            _ => self.body_start(tag),
        }
    }

    pub(super) fn cell_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            "td" | "th" => {
                self.end_cell(name)?;
                Ok(Flow::Done)
            }
            "body" | "caption" | "col" | "colgroup" | "html" => Err(Rejected),
            "table" | "tbody" | "tfoot" | "thead" | "tr" => {
                if !self.in_scope(name, Scope::Table) {
                    return Err(Rejected);
                }
                self.close_cell()?;
                Ok(Flow::Reprocess)
            }
            _ => self.body_end(name),
        }
    }

    /// `closeCell`, which `startTagTableOther` guards with the same scope test.
    fn close_cell(&mut self) -> Result<(), Rejected> {
        if self.in_scope("td", Scope::Table) {
            self.end_cell("td")
        } else if self.in_scope("th", Scope::Table) {
            self.end_cell("th")
        } else {
            Err(Rejected)
        }
    }

    fn end_cell(&mut self, name: &str) -> Result<(), Rejected> {
        if !self.in_scope(name, Scope::Table) {
            return Err(Rejected);
        }
        self.generate_implied_end_tags(Some(name));
        if self.current().name != name {
            return Err(Rejected);
        }
        self.open.pop();
        self.clear_formatting_to_marker();
        self.phase = Phase::InRow;
        Ok(())
    }
}
