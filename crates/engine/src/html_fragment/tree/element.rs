//! Open elements and html5rdf's element categories (`html5rdf.constants`).

/// The namespaces html5rdf's tree builder creates elements in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::html_fragment) enum Namespace {
    Html,
    Svg,
    MathMl,
}

/// One element the tree builder inserted.
#[derive(Clone, Debug)]
pub(in crate::html_fragment) struct Element {
    pub(super) name: String,
    pub(super) namespace: Namespace,
    pub(super) attributes: Vec<(String, String)>,
}

/// The element lists `treebuilders.base.listElementsMap` scopes by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Default,
    Button,
    List,
    Table,
    Select,
}

impl Element {
    pub(super) fn new(name: &str, namespace: Namespace, attributes: &[(String, String)]) -> Self {
        Self {
            name: name.to_owned(),
            namespace,
            attributes: attributes.to_vec(),
        }
    }

    pub(super) fn is_html(&self, name: &str) -> bool {
        self.namespace == Namespace::Html && self.name == name
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(attribute, _)| attribute == name)
            .map(|(_, value)| value.as_str())
    }

    /// `isMatchingFormattingElement`: same name, namespace and attribute map.
    pub(super) fn matches_formatting(&self, other: &Self) -> bool {
        self.name == other.name
            && self.namespace == other.namespace
            && self.attributes.len() == other.attributes.len()
            && self
                .attributes
                .iter()
                .all(|(name, value)| other.attribute(name) == Some(value))
    }

    /// Whether this element ends a search for `target` in `scope`.
    pub(super) fn bounds(&self, scope: Scope) -> bool {
        match scope {
            Scope::Default => self.is_scoping(),
            Scope::Button => self.is_scoping() || self.is_html("button"),
            Scope::List => self.is_scoping() || self.is_html("ol") || self.is_html("ul"),
            Scope::Table => self.is_html("html") || self.is_html("table"),
            Scope::Select => !(self.is_html("optgroup") || self.is_html("option")),
        }
    }

    fn is_scoping(&self) -> bool {
        match self.namespace {
            Namespace::Html => matches!(
                self.name.as_str(),
                "applet" | "caption" | "html" | "marquee" | "object" | "table" | "td" | "th"
            ),
            Namespace::MathMl => {
                matches!(
                    self.name.as_str(),
                    "annotation-xml" | "mi" | "mn" | "mo" | "ms" | "mtext"
                )
            }
            Namespace::Svg => matches!(self.name.as_str(), "desc" | "foreignObject" | "title"),
        }
    }

    pub(super) fn is_special(&self) -> bool {
        match self.namespace {
            Namespace::Html => is_special_html(&self.name),
            Namespace::Svg => self.name == "foreignObject",
            Namespace::MathMl => false,
        }
    }

    /// `isHTMLIntegrationPoint`.
    pub(super) fn is_html_integration_point(&self) -> bool {
        match self.namespace {
            Namespace::MathMl if self.name == "annotation-xml" => {
                self.attribute("encoding").is_some_and(|encoding| {
                    let encoding = encoding.to_ascii_lowercase();
                    encoding == "text/html" || encoding == "application/xhtml+xml"
                })
            }
            Namespace::Svg => matches!(self.name.as_str(), "desc" | "foreignObject" | "title"),
            _ => false,
        }
    }

    /// `isMathMLTextIntegrationPoint`.
    pub(super) fn is_mathml_text_integration_point(&self) -> bool {
        self.namespace == Namespace::MathMl
            && matches!(self.name.as_str(), "mi" | "mn" | "mo" | "ms" | "mtext")
    }
}

fn is_special_html(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "applet"
            | "area"
            | "article"
            | "aside"
            | "base"
            | "basefont"
            | "bgsound"
            | "blockquote"
            | "body"
            | "br"
            | "button"
            | "caption"
            | "center"
            | "col"
            | "colgroup"
            | "command"
            | "dd"
            | "details"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "embed"
            | "fieldset"
            | "figure"
            | "footer"
            | "form"
            | "frame"
            | "frameset"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "header"
            | "hr"
            | "html"
            | "iframe"
            | "image"
            | "img"
            | "input"
            | "isindex"
            | "li"
            | "link"
            | "listing"
            | "marquee"
            | "menu"
            | "meta"
            | "nav"
            | "noembed"
            | "noframes"
            | "noscript"
            | "object"
            | "ol"
            | "p"
            | "param"
            | "plaintext"
            | "pre"
            | "script"
            | "section"
            | "select"
            | "style"
            | "table"
            | "tbody"
            | "td"
            | "textarea"
            | "tfoot"
            | "th"
            | "thead"
            | "title"
            | "tr"
            | "ul"
            | "wbr"
            | "xmp"
    )
}

pub(super) fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// `generateImpliedEndTags` pops these names, in any namespace.
pub(super) fn has_implied_end_tag(name: &str) -> bool {
    matches!(
        name,
        "dd" | "dt" | "li" | "option" | "optgroup" | "p" | "rp" | "rt"
    )
}

/// Names `InBodyPhase.processEOF` allows to stay open.
pub(super) fn may_stay_open_at_eof(name: &str) -> bool {
    matches!(
        name,
        "dd" | "dt"
            | "li"
            | "p"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "body"
            | "html"
    )
}

/// `adjustSVGTagNames`, for the one adjusted name the tree builder reads back.
/// The other adjusted names never match an html5rdf name or category check.
pub(super) fn adjusted_svg_name(name: &str) -> &str {
    if name == "foreignobject" {
        "foreignObject"
    } else {
        name
    }
}
