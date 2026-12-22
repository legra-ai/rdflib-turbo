//! html5rdf's `HTMLParser` tree construction for a `div` fragment, keeping
//! only its error-free paths.
//!
//! Strict parsing raises at the first parse error, so every branch that calls
//! `parseError` returns [`Rejected`]. Text content and the produced DOM never
//! decide an error, so only the stack of open elements, the active formatting
//! elements, the form pointer and the insertion mode (html5rdf's "phase") are
//! kept. Phases that cannot be entered from a `div` fragment without an error
//! (head, frameset and after-body phases) are not represented.

mod element;
mod foreign;
mod in_body;
mod in_body_end;
mod in_select;
mod in_table;
mod stack;
mod table_rows;

use self::element::{Element, Namespace};
use super::Rejected;

/// A tokenizer state the tree builder switches to after a start tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TokenizerSwitch {
    Rcdata,
    Rawtext,
    Script,
    Plaintext,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    InSelectInTable,
}

/// Whether a handler consumed its token or returned it for reprocessing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Done,
    Reprocess,
}

/// A start tag token; `acknowledged` is html5rdf's `selfClosingAcknowledged`.
pub(super) struct StartTag {
    pub(super) name: String,
    pub(super) attributes: Vec<(String, String)>,
    pub(super) self_closing: bool,
    acknowledged: bool,
}

impl StartTag {
    pub(super) fn new(name: String, attributes: Vec<(String, String)>, self_closing: bool) -> Self {
        Self {
            name,
            attributes,
            self_closing,
            acknowledged: false,
        }
    }

    fn implied(name: &str) -> Self {
        Self::new(name.to_owned(), Vec::new(), false)
    }

    fn has_attribute(&self, name: &str) -> bool {
        self.attributes
            .iter()
            .any(|(attribute, _)| attribute == name)
    }
}

/// The token kinds `mainLoop` distinguishes when routing to foreign content.
#[derive(Clone, Copy)]
enum Routed<'a> {
    Start(&'a str),
    Text,
    Other,
}

/// A run of character tokens; only whether it holds a non-space matters.
#[derive(Clone, Copy)]
struct Text {
    has_non_space: bool,
}

/// One entry of the list of active formatting elements.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Formatting {
    Marker,
    Element(usize),
}

/// The tree builder state for one fragment.
pub(super) struct Tree {
    elements: Vec<Element>,
    open: Vec<usize>,
    formatting: Vec<Formatting>,
    form: Option<usize>,
    phase: Phase,
    original_phase: Phase,
    table_text_phase: Phase,
    table_text_has_non_space: bool,
    switch: Option<TokenizerSwitch>,
}

impl Tree {
    /// The state after html5rdf's fragment setup: an `html` root in `inBody`.
    pub(super) fn fragment() -> Self {
        Self {
            elements: vec![Element::new("html", Namespace::Html, &[])],
            open: vec![0],
            formatting: Vec::new(),
            form: None,
            phase: Phase::InBody,
            original_phase: Phase::InBody,
            table_text_phase: Phase::InBody,
            table_text_has_non_space: false,
            switch: None,
        }
    }

    /// The tokenizer's CDATA check: the current node is not an HTML element.
    pub(super) fn current_node_is_foreign(&self) -> bool {
        self.current().namespace != Namespace::Html
    }

    pub(super) fn characters(&mut self, text: &str) -> Result<(), Rejected> {
        let text = Text {
            has_non_space: text
                .chars()
                .any(|c| !matches!(c, '\t' | '\n' | '\u{c}' | ' ' | '\r')),
        };
        while self.dispatch_text(text)? == Flow::Reprocess {}
        Ok(())
    }

    /// Processes a start tag and returns the tokenizer state it selects.
    pub(super) fn start_tag(
        &mut self,
        mut tag: StartTag,
    ) -> Result<Option<TokenizerSwitch>, Rejected> {
        while self.dispatch_start(&mut tag)? == Flow::Reprocess {}
        if tag.self_closing && !tag.acknowledged {
            return Err(Rejected);
        }
        Ok(self.switch.take())
    }

    pub(super) fn end_tag(&mut self, name: &str) -> Result<(), Rejected> {
        while self.dispatch_end(name)? == Flow::Reprocess {}
        Ok(())
    }

    pub(super) fn comment(&mut self) -> Result<(), Rejected> {
        if self.uses_foreign_content(Routed::Other) || self.phase != Phase::InTableText {
            return Ok(());
        }
        self.flush_table_text();
        Ok(())
    }

    pub(super) fn end_of_input(&mut self) -> Result<(), Rejected> {
        loop {
            match self.phase {
                Phase::InBody | Phase::InCaption | Phase::InCell => return self.body_eof(),
                Phase::Text => return Err(Rejected),
                Phase::InTableText => self.flush_table_text(),
                Phase::InColumnGroup => {
                    if self.current().name == "html" {
                        return Ok(());
                    }
                    self.close_column_group()?;
                }
                Phase::InTable
                | Phase::InTableBody
                | Phase::InRow
                | Phase::InSelect
                | Phase::InSelectInTable => {
                    return if self.current().name == "html" {
                        Ok(())
                    } else {
                        Err(Rejected)
                    };
                }
            }
        }
    }

    /// `InBodyPhase.processEOF`.
    fn body_eof(&self) -> Result<(), Rejected> {
        if self
            .open
            .iter()
            .all(|&id| element::may_stay_open_at_eof(&self.elements[id].name))
        {
            Ok(())
        } else {
            Err(Rejected)
        }
    }

    /// The `mainLoop` test that sends a token to `inForeignContent`.
    fn uses_foreign_content(&self, token: Routed<'_>) -> bool {
        let current = self.current();
        if current.namespace == Namespace::Html {
            return false;
        }
        let start_or_text = matches!(token, Routed::Start(_) | Routed::Text);
        let html_in_mathml_text = match token {
            Routed::Start(name) => !matches!(name, "mglyph" | "malignmark"),
            Routed::Text => true,
            Routed::Other => false,
        };
        let svg_in_annotation = current.namespace == Namespace::MathMl
            && current.name == "annotation-xml"
            && matches!(token, Routed::Start("svg"));
        !((current.is_mathml_text_integration_point() && html_in_mathml_text)
            || svg_in_annotation
            || (current.is_html_integration_point() && start_or_text))
    }

    fn dispatch_text(&mut self, text: Text) -> Result<Flow, Rejected> {
        if self.uses_foreign_content(Routed::Text) {
            return Ok(Flow::Done);
        }
        match self.phase {
            // inBody also reconstructs for space characters; inCaption and
            // inCell forward only non-space characters to inBody.
            Phase::InBody => {
                self.reconstruct_formatting();
                Ok(Flow::Done)
            }
            Phase::InCaption | Phase::InCell => {
                if text.has_non_space {
                    self.reconstruct_formatting();
                }
                Ok(Flow::Done)
            }
            Phase::InTable | Phase::InTableBody | Phase::InRow => {
                self.table_text_phase = self.phase;
                self.table_text_has_non_space = text.has_non_space;
                self.phase = Phase::InTableText;
                Ok(Flow::Done)
            }
            Phase::InTableText => {
                self.table_text_has_non_space |= text.has_non_space;
                Ok(Flow::Done)
            }
            Phase::InColumnGroup if text.has_non_space => {
                self.close_column_group()?;
                Ok(Flow::Reprocess)
            }
            Phase::Text | Phase::InColumnGroup | Phase::InSelect | Phase::InSelectInTable => {
                Ok(Flow::Done)
            }
        }
    }

    fn dispatch_start(&mut self, tag: &mut StartTag) -> Result<Flow, Rejected> {
        if self.uses_foreign_content(Routed::Start(&tag.name)) {
            return self.foreign_start(tag);
        }
        self.start_in(self.phase, tag)
    }

    fn start_in(&mut self, phase: Phase, tag: &mut StartTag) -> Result<Flow, Rejected> {
        match phase {
            Phase::InBody => self.body_start(tag),
            Phase::Text => Err(Rejected),
            Phase::InTable => self.table_start(tag),
            Phase::InTableText => Ok(self.leave_table_text()),
            Phase::InCaption => self.caption_start(tag),
            Phase::InColumnGroup => self.column_group_start(tag),
            Phase::InTableBody => self.table_body_start(tag),
            Phase::InRow => self.row_start(tag),
            Phase::InCell => self.cell_start(tag),
            Phase::InSelect => self.select_start(tag),
            Phase::InSelectInTable => self.select_in_table_start(tag),
        }
    }

    fn dispatch_end(&mut self, name: &str) -> Result<Flow, Rejected> {
        if self.uses_foreign_content(Routed::Other) {
            return self.foreign_end(name);
        }
        self.end_in(self.phase, name)
    }

    fn end_in(&mut self, phase: Phase, name: &str) -> Result<Flow, Rejected> {
        match phase {
            Phase::InBody => self.body_end(name),
            Phase::Text => {
                self.open.pop();
                self.phase = self.original_phase;
                Ok(Flow::Done)
            }
            Phase::InTable => self.table_end(name),
            Phase::InTableText => Ok(self.leave_table_text()),
            Phase::InCaption => self.caption_end(name),
            Phase::InColumnGroup => self.column_group_end(name),
            Phase::InTableBody => self.table_body_end(name),
            Phase::InRow => self.row_end(name),
            Phase::InCell => self.cell_end(name),
            Phase::InSelect => self.select_end(name),
            Phase::InSelectInTable => self.select_in_table_end(name),
        }
    }

    /// `InTableTextPhase`: flush, return to the table phase, reprocess.
    fn leave_table_text(&mut self) -> Flow {
        self.flush_table_text();
        Flow::Reprocess
    }

    fn flush_table_text(&mut self) {
        if self.table_text_has_non_space {
            // InTablePhase.insertText goes through inBody's processCharacters.
            self.reconstruct_formatting();
        }
        self.table_text_has_non_space = false;
        self.phase = self.table_text_phase;
    }
}
