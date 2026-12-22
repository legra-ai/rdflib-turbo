//! `InBodyPhase` end tags.

use super::element::{self, Scope};
use super::{Flow, Rejected, Tree};

impl Tree {
    pub(super) fn body_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        match name {
            // A fragment has no body element, so `body` is never in scope.
            "body" | "br" => return Err(Rejected),
            // `endTagHtml` ignores the tag when no body is in scope.
            "html" => {}
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details"
            | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer"
            | "header" | "hgroup" | "listing" | "main" | "menu" | "nav" | "ol" | "pre"
            | "section" | "summary" | "ul" => self.block_end(name)?,
            "form" => self.form_end()?,
            "p" => self.body_p_end()?,
            "dd" | "dt" | "li" => {
                let scope = if name == "li" {
                    Scope::List
                } else {
                    Scope::Default
                };
                if !self.in_scope(name, scope) {
                    return Err(Rejected);
                }
                self.generate_implied_end_tags(Some(name));
                self.expect_current(name)?;
                self.pop_until_named(name);
            }
            name if element::is_heading(name) => self.heading_end(name)?,
            "a" | "b" | "big" | "code" | "em" | "font" | "i" | "nobr" | "s" | "small"
            | "strike" | "strong" | "tt" | "u" => self.formatting_end(name)?,
            "applet" | "marquee" | "object" => {
                let in_scope = self.in_scope(name, Scope::Default);
                if in_scope {
                    self.generate_implied_end_tags(None);
                }
                self.expect_current(name)?;
                if in_scope {
                    self.pop_until_named(name);
                    self.clear_formatting_to_marker();
                }
            }
            _ => self.other_end(name)?,
        }
        Ok(Flow::Done)
    }

    /// The current node must now be named `name`, in any namespace.
    fn expect_current(&self, name: &str) -> Result<(), Rejected> {
        if self.current().name == name {
            Ok(())
        } else {
            Err(Rejected)
        }
    }

    fn block_end(&mut self, name: &str) -> Result<(), Rejected> {
        let in_scope = self.in_scope(name, Scope::Default);
        if in_scope {
            self.generate_implied_end_tags(None);
        }
        self.expect_current(name)?;
        if in_scope {
            self.pop_until_named(name);
        }
        Ok(())
    }

    fn form_end(&mut self) -> Result<(), Rejected> {
        let node = self.form.take().ok_or(Rejected)?;
        if !self.node_in_scope(node) {
            return Err(Rejected);
        }
        self.generate_implied_end_tags(None);
        if self.current_id() != node {
            return Err(Rejected);
        }
        self.remove_open(node);
        Ok(())
    }

    /// `endTagP`; without a `p` in button scope html5rdf reports an error.
    pub(super) fn body_p_end(&mut self) -> Result<(), Rejected> {
        if !self.in_scope("p", Scope::Button) {
            return Err(Rejected);
        }
        self.generate_implied_end_tags(Some("p"));
        self.expect_current("p")?;
        self.pop_until_named("p");
        Ok(())
    }

    fn heading_end(&mut self, name: &str) -> Result<(), Rejected> {
        let open_heading = ["h1", "h2", "h3", "h4", "h5", "h6"]
            .into_iter()
            .find(|heading| self.in_scope(heading, Scope::Default));
        if open_heading.is_some() {
            self.generate_implied_end_tags(None);
        }
        self.expect_current(name)?;
        if open_heading.is_some() {
            while let Some(id) = self.open.pop() {
                if element::is_heading(&self.element(id).name) {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The adoption agency algorithm up to its first parse error: without
    /// an error the formatting element is the current node and is popped.
    fn formatting_end(&mut self, name: &str) -> Result<(), Rejected> {
        let Some(node) = self.formatting_element(name) else {
            return self.other_end(name);
        };
        let open = self.is_open(node);
        if open && !self.in_scope(&self.element(node).name.clone(), Scope::Default) {
            return self.other_end(name);
        }
        if !open || self.current_id() != node {
            return Err(Rejected);
        }
        self.open.pop();
        self.remove_formatting(node);
        Ok(())
    }

    /// `endTagOther`: the nearest open element named `name` closes, unless a
    /// special element comes first.
    pub(super) fn other_end(&mut self, name: &str) -> Result<(), Rejected> {
        for index in (0..self.open.len()).rev() {
            let id = self.open[index];
            let node = self.element(id);
            if node.name == name {
                self.generate_implied_end_tags(Some(name));
                self.expect_current(name)?;
                while self.open.pop().is_some_and(|popped| popped != id) {}
                return Ok(());
            }
            if node.is_special() {
                return Err(Rejected);
            }
        }
        Err(Rejected)
    }
}
