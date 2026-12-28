//! Lexical spaces of the RDF datatypes that hold text.

use oxilangtag::LanguageTag;

/// rdf:PlainLiteral: the last `@` starts a language tag, which can be empty.
pub(super) fn plain(text: &str) -> bool {
    text.rsplit_once('@')
        .is_some_and(|(_, tag)| tag.is_empty() || LanguageTag::parse(tag).is_ok())
}

/// rdf:XMLLiteral (RDF 1.1 Concepts, section 5.2): text that becomes a well-formed
/// XML document with namespaces between a start tag and an end tag.
pub(super) fn xml_content(text: &str) -> bool {
    // bounded: one scalar lexical value.
    let embedded = format!("<x>{text}</x>");
    let Ok(document) = roxmltree::Document::parse(&embedded) else {
        return false;
    };
    // The content can't end the surrounding element and start another one.
    document.root_element().range() == (0..embedded.len())
        // Namespaces 1.0: only the default prefix can be undeclared.
        && document.descendants().all(|node| {
            node.namespaces()
                .all(|ns| ns.name().is_none() || !ns.uri().is_empty())
        })
}
