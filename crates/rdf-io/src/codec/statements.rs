//! Codec statements as the store's exact terms.

use std::borrow::Cow;

use borrow_or_share::Bos;
use oxrdf::{
    BaseDirection, BlankNode, GraphNameRef, LiteralRef, NamedNode, NamedNodeRef, NamedOrBlankNode,
    NamedOrBlankNodeRef, QuadRef, TermRef,
};
use rdf_structural_model as model;
use rdf_structural_model::{BlankNodeId, DatatypeOrigin, LiteralFacets};

use super::TRIPLE_TERM_LIMIT;
use super::blank_nodes::BlankNodes;
use super::xml_literal::XmlLiteralText;
use crate::{DocumentParser, ParseError};

/// The text of a codec term: owned, or lent by the reader.
pub(super) trait Text: Bos<str> + AsRef<str> {}
impl<T: Bos<str> + AsRef<str>> Text for T {}

const RDF_XML_LITERAL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#XMLLiteral";

/// Buffers for literal text that differs from the codec's.
#[derive(Default)]
struct LiteralText {
    /// A language tag in lower case.
    language: String,
    xml: XmlLiteralText,
}

/// The literal of a codec whose terms are not the shared model's, with
/// RDFLib's identity. `written` tells `"a"^^xsd:string` from `"a"`. `buffer`
/// holds a language tag that is not in lower case.
pub(super) fn literal_ref<'a>(
    lexical: &'a str,
    datatype: &'a str,
    written: bool,
    language: Option<(&'a str, Option<model::BaseDirection>)>,
    buffer: &'a mut String,
) -> LiteralRef<'a> {
    let Some((tag, direction)) = language else {
        return if datatype == model::XSD_STRING && !written {
            LiteralRef::new_simple_literal(lexical)
        } else {
            LiteralRef::new_typed_literal(lexical, NamedNodeRef::new_unchecked(datatype))
        };
    };
    let tag = lower_case(tag, buffer);
    match direction {
        None => LiteralRef::new_language_tagged_literal_unchecked(lexical, tag),
        Some(direction) => LiteralRef::new_directional_language_tagged_literal_unchecked(
            lexical,
            tag,
            match direction {
                model::BaseDirection::Ltr => BaseDirection::Ltr,
                model::BaseDirection::Rtl => BaseDirection::Rtl,
            },
        ),
    }
}

/// `tag` in lower case, in `buffer` unless it is already.
fn lower_case<'a>(tag: &'a str, buffer: &'a mut String) -> &'a str {
    if !tag.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return tag;
    }
    buffer.clear();
    buffer.push_str(tag);
    buffer.make_ascii_lowercase();
    buffer
}

/// Takes the statements of a codec and hands them to the caller's sink.
///
/// The codec has validated every IRI, label and language tag, so nothing is
/// checked again: this module is the only place that builds unchecked terms.
pub(crate) struct Statements<'p, S> {
    default_graph: GraphNameRef<'p>,
    named_graphs: bool,
    blank_nodes: BlankNodes,
    /// Text of the statement in hand that the document spells differently.
    text: LiteralText,
    sink: S,
}

impl<'p, S> Statements<'p, S> {
    pub(crate) fn new(parser: &'p DocumentParser<'_>, sink: S) -> Self {
        Self {
            default_graph: parser.default_graph.as_ref(),
            named_graphs: parser.named_graphs,
            blank_nodes: BlankNodes::new(!parser.rename_blank_nodes),
            text: LiteralText::default(),
            sink,
        }
    }

    /// Hand over one statement.
    ///
    /// `origin` tells `"a"` from `"a"^^xsd:string`, which are one term to the
    /// codec and two to RDFLib. `label` is the document's name for a node.
    pub(super) fn accept<T: Text, E: From<ParseError>>(
        &mut self,
        triple: &model::Triple<T>,
        graph: &model::GraphName<T>,
        origin: Option<DatatypeOrigin>,
        label: impl for<'b> Fn(&'b BlankNodeId<T>) -> Option<Cow<'b, str>>,
    ) -> Result<(), E>
    where
        S: FnMut(QuadRef<'_>) -> Result<(), E>,
    {
        let nodes = &self.blank_nodes;
        let identity = |blank: &BlankNodeId<T>| nodes.identity(blank.label(), || label(blank));
        let (subject_node, object_node, graph_node, nested);
        let subject: NamedOrBlankNodeRef<'_> = match triple.subject() {
            model::Subject::Iri(iri) => NamedNodeRef::new_unchecked(iri.as_str()).into(),
            model::Subject::BlankNode(blank) => {
                subject_node = identity(blank);
                subject_node.as_ref().into()
            }
            model::Subject::Extension(never) => match *never {},
        };
        let object: TermRef<'_> = match triple.object() {
            model::Term::Iri(iri) => NamedNodeRef::new_unchecked(iri.as_str()).into(),
            model::Term::BlankNode(blank) => {
                object_node = identity(blank);
                object_node.as_ref().into()
            }
            model::Term::Literal(literal) => Self::literal(literal, origin, &mut self.text).into(),
            model::Term::Triple(triple) => {
                nested = Self::triple(triple, origin, &identity, &mut self.text, 1)?;
                TermRef::Triple(&nested)
            }
            model::Term::Extension(never) => match *never {},
        };
        let graph: GraphNameRef<'_> = match graph {
            model::GraphName::Default => self.default_graph,
            _ if !self.named_graphs => return Err(ParseError::named_graph().into()),
            model::GraphName::Iri(iri) => NamedNodeRef::new_unchecked(iri.as_str()).into(),
            model::GraphName::BlankNode(blank) => {
                graph_node = identity(blank);
                graph_node.as_ref().into()
            }
            model::GraphName::Extension(never) => match *never {},
        };
        let predicate = NamedNodeRef::new_unchecked(triple.predicate().as_str());
        (self.sink)(QuadRef::new(subject, predicate, object, graph))
    }

    /// The literal with RDFLib's identity. Language tags are lower case in
    /// the store.
    fn literal<'a, T: Text>(
        literal: &'a model::Literal<T>,
        origin: Option<DatatypeOrigin>,
        text: &'a mut LiteralText,
    ) -> LiteralRef<'a> {
        let lexical = literal.lexical();
        match literal.metadata().facets() {
            LiteralFacets::None => {
                let datatype = literal.metadata().datatype().as_str();
                if datatype == model::XSD_STRING && origin != Some(DatatypeOrigin::Written) {
                    LiteralRef::new_simple_literal(lexical)
                } else {
                    // Only RDF/XML implies this datatype, by its parse type.
                    let lexical =
                        if datatype == RDF_XML_LITERAL && origin == Some(DatatypeOrigin::Implied) {
                            text.xml.rdflib(lexical)
                        } else {
                            lexical
                        };
                    LiteralRef::new_typed_literal(lexical, NamedNodeRef::new_unchecked(datatype))
                }
            }
            LiteralFacets::Language(tag) => {
                Self::tagged(literal, (tag.as_str(), None), &mut text.language)
            }
            LiteralFacets::Directional {
                language: tag,
                direction,
            } => Self::tagged(
                literal,
                (tag.as_str(), Some(*direction)),
                &mut text.language,
            ),
        }
    }

    fn tagged<'a, T: Text>(
        literal: &'a model::Literal<T>,
        language: (&'a str, Option<model::BaseDirection>),
        buffer: &'a mut String,
    ) -> LiteralRef<'a> {
        let datatype = literal.metadata().datatype().as_str();
        literal_ref(literal.lexical(), datatype, false, Some(language), buffer)
    }

    /// A triple term, which the store's borrowed terms hold by reference.
    /// `depth` counts it and the ones around it: a codec may allow more than
    /// the store does.
    fn triple<T: Text>(
        triple: &model::Triple<T>,
        origin: Option<DatatypeOrigin>,
        identity: &impl Fn(&BlankNodeId<T>) -> BlankNode,
        text: &mut LiteralText,
        depth: usize,
    ) -> Result<oxrdf::Triple, ParseError> {
        if depth > TRIPLE_TERM_LIMIT {
            return Err(ParseError::TripleTermNesting {
                limit: TRIPLE_TERM_LIMIT,
            });
        }
        let subject: NamedOrBlankNode = match triple.subject() {
            model::Subject::Iri(iri) => NamedNode::new_unchecked(iri.as_str()).into(),
            model::Subject::BlankNode(blank) => identity(blank).into(),
            model::Subject::Extension(never) => match *never {},
        };
        let object: oxrdf::Term = match triple.object() {
            model::Term::Iri(iri) => NamedNode::new_unchecked(iri.as_str()).into(),
            model::Term::BlankNode(blank) => identity(blank).into(),
            model::Term::Literal(literal) => {
                Self::literal(literal, origin, text).into_owned().into()
            }
            model::Term::Triple(triple) => {
                Self::triple(triple, origin, identity, text, depth + 1)?.into()
            }
            model::Term::Extension(never) => match *never {},
        };
        Ok(oxrdf::Triple::new(
            subject,
            NamedNode::new_unchecked(triple.predicate().as_str()),
            object,
        ))
    }
}
