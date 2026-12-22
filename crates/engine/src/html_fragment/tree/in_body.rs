//! `InBodyPhase` start tags, and the `InHeadPhase` start tags it forwards.

use super::element::{self, Namespace, Scope};
use super::{Flow, Phase, Rejected, StartTag, TokenizerSwitch, Tree};

impl Tree {
    pub(super) fn body_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match tag.name.as_str() {
            "base" | "basefont" | "bgsound" | "command" | "link" | "meta" | "script" | "style"
            | "title" => self.head_start(tag),
            "html" | "body" | "frameset" | "image" | "isindex" | "caption" | "col" | "colgroup"
            | "frame" | "head" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => {
                return Err(Rejected);
            }
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dir"
            | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer" | "header"
            | "hgroup" | "main" | "menu" | "nav" | "ol" | "p" | "section" | "summary" | "ul"
            | "pre" | "listing" => {
                self.close_p_in_button_scope()?;
                self.insert_html(tag);
            }
            name if element::is_heading(name) => {
                self.close_p_in_button_scope()?;
                if element::is_heading(&self.current().name) {
                    return Err(Rejected);
                }
                self.insert_html(tag);
            }
            "form" => {
                if self.form.is_some() {
                    return Err(Rejected);
                }
                self.close_p_in_button_scope()?;
                self.form = Some(self.insert_html(tag));
            }
            "li" | "dd" | "dt" => self.list_item_start(tag)?,
            "plaintext" => {
                self.close_p_in_button_scope()?;
                self.insert_html(tag);
                self.switch = Some(TokenizerSwitch::Plaintext);
            }
            "a" => {
                if self.formatting_element("a").is_some() {
                    return Err(Rejected);
                }
                self.reconstruct_formatting();
                self.add_formatting(tag);
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong"
            | "tt" | "u" => {
                self.reconstruct_formatting();
                self.add_formatting(tag);
            }
            "nobr" => {
                self.reconstruct_formatting();
                if self.in_scope("nobr", Scope::Default) {
                    return Err(Rejected);
                }
                self.add_formatting(tag);
            }
            "button" => {
                if self.in_scope("button", Scope::Default) {
                    return Err(Rejected);
                }
                self.reconstruct_formatting();
                self.insert_html(tag);
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct_formatting();
                self.insert_html(tag);
                self.push_marker();
            }
            "xmp" => {
                self.close_p_in_button_scope()?;
                self.reconstruct_formatting();
                self.text_element(tag, TokenizerSwitch::Rawtext);
            }
            "table" => {
                // The fragment is in no-quirks mode.
                self.close_p_in_button_scope()?;
                self.insert_html(tag);
                self.phase = Phase::InTable;
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" | "input" => {
                self.reconstruct_formatting();
                self.insert_void(tag);
            }
            "param" | "source" | "track" => self.insert_void(tag),
            "hr" => {
                self.close_p_in_button_scope()?;
                self.insert_void(tag);
            }
            "textarea" => {
                self.insert_html(tag);
                self.switch = Some(TokenizerSwitch::Rcdata);
            }
            "iframe" | "noembed" | "noframes" => {
                self.text_element(tag, TokenizerSwitch::Rawtext);
            }
            "select" => {
                self.reconstruct_formatting();
                self.insert_html(tag);
                self.phase = match self.phase {
                    Phase::InTable
                    | Phase::InCaption
                    | Phase::InColumnGroup
                    | Phase::InTableBody
                    | Phase::InRow
                    | Phase::InCell => Phase::InSelectInTable,
                    _ => Phase::InSelect,
                };
            }
            "rp" | "rt" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end_tags(None);
                    if self.current().name != "ruby" {
                        return Err(Rejected);
                    }
                }
                self.insert_html(tag);
            }
            "option" | "optgroup" => {
                if self.current().name == "option" {
                    self.end_in(self.phase, "option")?;
                }
                self.reconstruct_formatting();
                self.insert_html(tag);
            }
            "math" => self.foreign_root(tag, Namespace::MathMl),
            "svg" => self.foreign_root(tag, Namespace::Svg),
            // Scripting is disabled, so noscript is an ordinary element.
            _ => {
                self.reconstruct_formatting();
                self.insert_html(tag);
            }
        }
        Ok(Flow::Done)
    }

    /// The `InHeadPhase` handlers inBody, inTable and inSelect forward to.
    pub(super) fn head_start(&mut self, tag: &mut StartTag) {
        match tag.name.as_str() {
            "title" => self.text_element(tag, TokenizerSwitch::Rcdata),
            "style" | "noframes" => self.text_element(tag, TokenizerSwitch::Rawtext),
            "script" => self.text_element(tag, TokenizerSwitch::Script),
            _ => self.insert_void(tag),
        }
    }

    /// `parseRCDataRawtext` and `startTagScript`: the text phase.
    fn text_element(&mut self, tag: &StartTag, switch: TokenizerSwitch) {
        self.insert_html(tag);
        self.switch = Some(switch);
        self.original_phase = self.phase;
        self.phase = Phase::Text;
    }

    fn foreign_root(&mut self, tag: &mut StartTag, namespace: Namespace) {
        self.reconstruct_formatting();
        let name = tag.name.clone();
        self.insert(&name, namespace, tag);
        if tag.self_closing {
            self.open.pop();
            tag.acknowledged = true;
        }
    }

    fn list_item_start(&mut self, tag: &StartTag) -> Result<(), Rejected> {
        let stops: &[&str] = if tag.name == "li" {
            &["li"]
        } else {
            &["dt", "dd"]
        };
        for &id in self.open.clone().iter().rev() {
            let node = self.element(id);
            if stops.contains(&node.name.as_str()) {
                let name = node.name.clone();
                self.end_in(self.phase, &name)?;
                break;
            }
            if node.is_special() && !matches!(node.name.as_str(), "address" | "div" | "p") {
                break;
            }
        }
        if self.in_scope("p", Scope::Button) {
            self.end_in(self.phase, "p")?;
        }
        self.insert_html(tag);
        Ok(())
    }

    /// `startTagCloseP`'s guard: an open `p` in button scope is ended first.
    fn close_p_in_button_scope(&mut self) -> Result<(), Rejected> {
        if self.in_scope("p", Scope::Button) {
            self.body_p_end()?;
        }
        Ok(())
    }
}
