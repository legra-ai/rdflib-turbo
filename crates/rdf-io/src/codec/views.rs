//! The store's terms as the borrowed views that the codec writers take.
//!
//! Every codec has its own view types of the same shape, so the conversion is
//! written once, as a macro. Nothing is copied or validated: the terms come
//! from the store.

/// Define `with_triple` and `graph` for the views of one codec. `$written`
/// marks a literal view whose datatype the document must state.
macro_rules! codec_views {
    ($codec:ident, |$view:ident| $written:expr) => {
        use $codec::{
            BlankNodeView, IriView, LanguageView, LiteralView, NestedView, ObjectView, SubjectView,
            TripleView,
        };

        const SCOPE_VIEW: IriView<'static> = IriView::new_unchecked($crate::codec::SCOPE);

        fn blank(node: oxrdf::BlankNodeRef<'_>) -> Option<BlankNodeView<'_>> {
            BlankNodeView::try_new(SCOPE_VIEW, node.as_str()).ok()
        }

        /// `None` for a datatype that needs a language tag, without one.
        fn literal(literal: oxrdf::LiteralRef<'_>) -> Option<LiteralView<'_>> {
            let lexical = literal.value();
            if let Some(tag) = literal.language_tag() {
                let tag = LanguageView::new_unchecked(tag.text());
                return Some(match literal.direction() {
                    None => LiteralView::language_tagged(lexical, tag),
                    Some(direction) => LiteralView::directional(
                        lexical,
                        tag,
                        match direction {
                            oxrdf::BaseDirection::Ltr => rdf_structural_model::BaseDirection::Ltr,
                            oxrdf::BaseDirection::Rtl => rdf_structural_model::BaseDirection::Rtl,
                        },
                    ),
                });
            }
            if !literal.has_explicit_datatype() {
                return Some(LiteralView::string(lexical));
            }
            let datatype = IriView::new_unchecked(literal.datatype().as_str());
            let $view = LiteralView::typed(lexical, datatype).ok()?;
            Some($written)
        }

        fn subject(subject: oxrdf::NamedOrBlankNodeRef<'_>) -> Option<SubjectView<'_>> {
            Some(match subject {
                oxrdf::NamedOrBlankNodeRef::NamedNode(node) => {
                    SubjectView::Iri(IriView::new_unchecked(node.as_str()))
                }
                oxrdf::NamedOrBlankNodeRef::BlankNode(node) => SubjectView::BlankNode(blank(node)?),
            })
        }

        /// Lend `write` the view of `triple`, or `None` when the codec has no
        /// view of one of its terms.
        #[inline]
        pub(in crate::codec) fn with_triple<R>(
            triple: oxrdf::TripleRef<'_>,
            write: impl FnOnce(Option<TripleView<'_>>) -> R,
        ) -> R {
            let object = match triple.object {
                oxrdf::TermRef::NamedNode(node) => {
                    Some(ObjectView::Iri(IriView::new_unchecked(node.as_str())))
                }
                oxrdf::TermRef::BlankNode(node) => blank(node).map(ObjectView::BlankNode),
                oxrdf::TermRef::Literal(node) => literal(node).map(ObjectView::Literal),
                oxrdf::TermRef::Triple(term) => return with_nested(triple, term, write),
            };
            write(view(triple, object))
        }

        fn view<'a>(
            triple: oxrdf::TripleRef<'a>,
            object: Option<ObjectView<'a>>,
        ) -> Option<TripleView<'a>> {
            Some(TripleView::new(
                subject(triple.subject)?,
                IriView::new_unchecked(triple.predicate.as_str()),
                object?,
            ))
        }

        /// A triple term's view borrows the view of the triple inside it, so
        /// each level is held by its own call. The store bounds the nesting.
        fn with_nested<R>(
            triple: oxrdf::TripleRef<'_>,
            term: &oxrdf::Triple,
            write: impl FnOnce(Option<TripleView<'_>>) -> R,
        ) -> R {
            // One type of `write` for every level.
            let mut write = Some(write);
            let mut result = None;
            nest(term.as_ref(), &mut |inner| {
                let object = inner.map(|inner| ObjectView::Triple(NestedView::from(inner)));
                result = write.take().map(|write| write(view(triple, object)));
            });
            result.expect("every level calls the one outside it once")
        }

        fn nest(triple: oxrdf::TripleRef<'_>, outer: &mut dyn FnMut(Option<&TripleView<'_>>)) {
            if let oxrdf::TermRef::Triple(term) = triple.object {
                nest(term.as_ref(), &mut |inner| {
                    let object = inner.map(|inner| ObjectView::Triple(NestedView::from(inner)));
                    outer(view(triple, object).as_ref());
                });
            } else {
                with_triple(triple, |inner| outer(inner.as_ref()));
            }
        }
    };
}

/// Define `graph` for the views of a codec whose documents name graphs.
macro_rules! codec_graph_view {
    ($codec:ident) => {
        use $codec::GraphView;

        #[inline]
        pub(in crate::codec) fn graph(graph: oxrdf::GraphNameRef<'_>) -> Option<GraphView<'_>> {
            Some(match graph {
                oxrdf::GraphNameRef::DefaultGraph => GraphView::Default,
                oxrdf::GraphNameRef::NamedNode(node) => {
                    GraphView::Iri(IriView::new_unchecked(node.as_str()))
                }
                oxrdf::GraphNameRef::BlankNode(node) => GraphView::BlankNode(blank(node)?),
            })
        }
    };
}

pub(super) mod line {
    use rdf_line_codec::DatatypeOrigin;

    codec_views!(rdf_line_codec, |view| view
        .with_datatype_origin(DatatypeOrigin::Written));
    codec_graph_view!(rdf_line_codec);
}

pub(super) mod turtle {
    use rdf_turtle_codec::DatatypeOrigin;

    codec_views!(rdf_turtle_codec, |view| view
        .with_datatype_origin(DatatypeOrigin::Written));
    codec_graph_view!(rdf_turtle_codec);
}

/// RDF/XML writes `xsd:string` without its datatype, as Oxigraph did.
pub(super) mod xml {
    codec_views!(rdf_xml_codec, |view| view);
}

/// Expanded JSON-LD writes `xsd:string` without its datatype, as Oxigraph did.
pub(super) mod jsonld {
    codec_views!(rdf_jsonld_codec, |view| view);
    codec_graph_view!(rdf_jsonld_codec);
}
