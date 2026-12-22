//! The stack of open elements and the active formatting elements
//! (`treebuilders.base.TreeBuilder` and `HTMLParser.resetInsertionMode`).

use super::element::{self, Element, Namespace, Scope};
use super::{Formatting, Phase, StartTag, Tree};

impl Tree {
    pub(super) fn current(&self) -> &Element {
        &self.elements[*self.open.last().expect("the html root stays open")]
    }

    pub(super) fn current_id(&self) -> usize {
        *self.open.last().expect("the html root stays open")
    }

    pub(super) fn element(&self, id: usize) -> &Element {
        &self.elements[id]
    }

    pub(super) fn insert(&mut self, name: &str, namespace: Namespace, tag: &StartTag) -> usize {
        self.insert_element(Element::new(name, namespace, &tag.attributes))
    }

    pub(super) fn insert_html(&mut self, tag: &StartTag) -> usize {
        self.insert(&tag.name.clone(), Namespace::Html, tag)
    }

    fn insert_element(&mut self, element: Element) -> usize {
        let id = self.elements.len();
        self.elements.push(element);
        self.open.push(id);
        id
    }

    /// Inserts and immediately pops a void element, acknowledging `/`.
    pub(super) fn insert_void(&mut self, tag: &mut StartTag) {
        self.insert_html(tag);
        self.open.pop();
        tag.acknowledged = true;
    }

    /// `elementInScope` for an HTML element name.
    pub(super) fn in_scope(&self, name: &str, scope: Scope) -> bool {
        for &id in self.open.iter().rev() {
            let element = &self.elements[id];
            if element.is_html(name) {
                return true;
            }
            if element.bounds(scope) {
                return false;
            }
        }
        false
    }

    /// `elementInScope` for one exact element.
    pub(super) fn node_in_scope(&self, target: usize) -> bool {
        for &id in self.open.iter().rev() {
            if id == target {
                return true;
            }
            if self.elements[id].bounds(Scope::Default) {
                return false;
            }
        }
        false
    }

    pub(super) fn generate_implied_end_tags(&mut self, exclude: Option<&str>) {
        loop {
            let name = &self.current().name;
            if !element::has_implied_end_tag(name) || Some(name.as_str()) == exclude {
                return;
            }
            self.open.pop();
        }
    }

    /// Pops elements until one named `name` (any namespace) is popped.
    pub(super) fn pop_until_named(&mut self, name: &str) {
        while let Some(id) = self.open.pop() {
            if self.elements[id].name == name {
                return;
            }
        }
    }

    /// Pops elements until the current node is named one of `names`.
    pub(super) fn pop_to_named(&mut self, names: &[&str]) {
        while !names.contains(&self.current().name.as_str()) {
            self.open.pop();
        }
    }

    pub(super) fn is_open(&self, target: usize) -> bool {
        self.open.contains(&target)
    }

    pub(super) fn remove_open(&mut self, target: usize) {
        self.open.retain(|&id| id != target);
    }

    /// `elementInActiveFormattingElements`: after the last marker.
    pub(super) fn formatting_element(&self, name: &str) -> Option<usize> {
        for entry in self.formatting.iter().rev() {
            match *entry {
                Formatting::Marker => return None,
                Formatting::Element(id) if self.elements[id].name == name => return Some(id),
                Formatting::Element(_) => {}
            }
        }
        None
    }

    pub(super) fn remove_formatting(&mut self, target: usize) {
        if let Some(index) = self
            .formatting
            .iter()
            .position(|entry| *entry == Formatting::Element(target))
        {
            self.formatting.remove(index);
        }
    }

    /// `addFormattingElement`, with the three-element "Noah's Ark" limit.
    pub(super) fn add_formatting(&mut self, tag: &StartTag) {
        let id = self.insert_html(tag);
        let mut matching = Vec::new(); // bounded: stops at three matches
        for entry in self.formatting.iter().rev() {
            match *entry {
                Formatting::Marker => break,
                Formatting::Element(other)
                    if self.elements[other].matches_formatting(&self.elements[id]) =>
                {
                    matching.push(other);
                }
                Formatting::Element(_) => {}
            }
        }
        if matching.len() >= 3 {
            self.remove_formatting(matching[matching.len() - 1]);
        }
        self.formatting.push(Formatting::Element(id));
    }

    pub(super) fn push_marker(&mut self) {
        self.formatting.push(Formatting::Marker);
    }

    pub(super) fn clear_formatting_to_marker(&mut self) {
        while let Some(entry) = self.formatting.pop() {
            if entry == Formatting::Marker {
                return;
            }
        }
    }

    pub(super) fn reconstruct_formatting(&mut self) {
        let Some(&last) = self.formatting.last() else {
            return;
        };
        if self.is_settled(last) {
            return;
        }
        let mut index = self.formatting.len() - 1;
        while index > 0 && !self.is_settled(self.formatting[index - 1]) {
            index -= 1;
        }
        for position in index..self.formatting.len() {
            let Formatting::Element(id) = self.formatting[position] else {
                continue;
            };
            let clone = self.elements[id].clone();
            self.formatting[position] = Formatting::Element(self.insert_element(clone));
        }
    }

    fn is_settled(&self, entry: Formatting) -> bool {
        match entry {
            Formatting::Marker => true,
            Formatting::Element(id) => self.is_open(id),
        }
    }

    pub(super) fn reset_insertion_mode(&mut self) {
        for (depth, &id) in self.open.iter().enumerate().rev() {
            let element = &self.elements[id];
            // The root stands for the `div` context element.
            if depth == 0 {
                self.phase = Phase::InBody;
                return;
            }
            if element.namespace != Namespace::Html {
                continue;
            }
            let phase = match element.name.as_str() {
                "select" => Phase::InSelect,
                "td" | "th" => Phase::InCell,
                "tr" => Phase::InRow,
                "tbody" | "thead" | "tfoot" => Phase::InTableBody,
                "caption" => Phase::InCaption,
                "colgroup" => Phase::InColumnGroup,
                "table" => Phase::InTable,
                "head" | "body" => Phase::InBody,
                _ => continue,
            };
            self.phase = phase;
            return;
        }
    }
}
