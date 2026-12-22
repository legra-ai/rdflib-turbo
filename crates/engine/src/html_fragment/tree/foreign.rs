//! `InForeignContentPhase`.

use super::element;
use super::{Flow, Namespace, Phase, Rejected, StartTag, Tree};

impl Tree {
    pub(super) fn foreign_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        let breakout = is_breakout(&tag.name)
            || (tag.name == "font"
                && ["color", "face", "size"]
                    .iter()
                    .any(|name| tag.has_attribute(name)));
        if breakout {
            return Err(Rejected);
        }
        let namespace = self.current().namespace;
        let name = match namespace {
            Namespace::Svg => element::adjusted_svg_name(&tag.name).to_owned(),
            Namespace::Html | Namespace::MathMl => tag.name.clone(),
        };
        self.insert(&name, namespace, tag);
        if tag.self_closing {
            self.open.pop();
            tag.acknowledged = true;
        }
        Ok(Flow::Done)
    }

    /// Without an error the current node is the one the end tag names.
    pub(super) fn foreign_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        if self.current().name.to_ascii_lowercase() != name {
            return Err(Rejected);
        }
        if self.phase == Phase::InTableText {
            self.flush_table_text();
        }
        self.open.pop();
        Ok(Flow::Done)
    }
}

fn is_breakout(name: &str) -> bool {
    matches!(
        name,
        "b" | "big"
            | "blockquote"
            | "body"
            | "br"
            | "center"
            | "code"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "embed"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "hr"
            | "i"
            | "img"
            | "li"
            | "listing"
            | "menu"
            | "meta"
            | "nobr"
            | "ol"
            | "p"
            | "pre"
            | "ruby"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "strike"
            | "sub"
            | "sup"
            | "table"
            | "tt"
            | "u"
            | "ul"
            | "var"
    )
}
