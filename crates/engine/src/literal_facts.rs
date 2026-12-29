//! What rules say about literals, such as `"x" a ex:Known`.
//!
//! RDF has no literals as subjects, so these facts are kept apart from the graph that the rules
//! extend: later rules and the validation of the same call read them, the caller never gets them.
use oxigraph::model::*;
use spareval::{InternalQuad, TermCow};

use crate::{GraphRead, Result};

/// The facts about literals that one rule gave, which are in no graph of the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOutFacts {
    /// The shape that has the rule.
    pub shape: Term,
    /// The rule.
    pub rule: Term,
    /// How many facts.
    pub count: usize,
    /// One of them.
    pub example: GeneralizedTriple,
}

impl std::fmt::Display for LeftOutFacts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            shape,
            rule,
            count,
            example:
                GeneralizedTriple {
                    subject,
                    predicate,
                    object,
                },
        } = self;
        let (facts, are) = if *count == 1 {
            ("fact", "is")
        } else {
            ("facts", "are")
        };
        write!(
            formatter,
            "Shape {shape}: its rule {rule} gives {count} {facts} about a literal, such as \
             {subject} {predicate} {object}. Rules and validation use them, but they {are} not in the result, because \
             RDF has no literals as subjects"
        )
    }
}

/// The facts about literals of one call.
#[derive(Default)]
pub(crate) struct LiteralFacts {
    // Allocated by the first fact, so rules without literals never read an empty dataset.
    // bounded: like the other additions, by what the rules of the call give.
    facts: Option<GeneralizedDataset>,
    // bounded: one for each rule.
    left_out: Vec<LeftOutFacts>,
}

impl LiteralFacts {
    /// Whether the fact is new.
    pub fn insert(&mut self, shape: &Term, rule: &Term, fact: GeneralizedTriple) -> bool {
        let new = self
            .facts
            .get_or_insert_default()
            .insert(GeneralizedQuadRef {
                subject: fact.subject.as_ref(),
                predicate: fact.predicate.as_ref(),
                object: fact.object.as_ref(),
                graph_name: GraphNameRef::DefaultGraph,
            });
        if !new {
            return false;
        }
        match self
            .left_out
            .iter_mut()
            .find(|facts| &facts.rule == rule && &facts.shape == shape)
        {
            Some(facts) => facts.count += 1,
            None => self.left_out.push(LeftOutFacts {
                shape: shape.clone(),
                rule: rule.clone(),
                count: 1,
                example: fact,
            }),
        }
        true
    }

    /// The source together with these facts.
    pub fn with<'a, G: GraphRead + ?Sized>(&'a self, source: &'a G) -> WithLiteralFacts<'a, G> {
        WithLiteralFacts {
            source,
            facts: self.facts.as_ref(),
        }
    }

    pub fn into_left_out(self) -> Vec<LeftOutFacts> {
        self.left_out
    }
}

/// A borrowed source and what rules say about literals, in its default graph.
pub(crate) struct WithLiteralFacts<'a, G: GraphRead + ?Sized> {
    source: &'a G,
    facts: Option<&'a GeneralizedDataset>,
}

impl<'source, G: GraphRead + ?Sized> GraphRead for WithLiteralFacts<'source, G> {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        // The source does not know these facts.
        match self.facts {
            None => self.source.selected_focus_source(),
            Some(_) => None,
        }
    }

    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        match self.facts {
            None => self.source.selected_value_source(),
            Some(_) => None,
        }
    }

    fn boolean_object_state(
        &self,
        row: &GeneralizedQuad,
    ) -> Result<Option<crate::BuiltinBooleanState>> {
        self.source.boolean_object_state(row)
    }

    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, 'source, G> {
        let facts = self
            .facts
            .map(|facts| facts.matching_quads(subject, predicate, object, graph));
        self.source
            .matching_quads(subject, predicate, object, graph)
            .chain(facts.into_iter().flatten())
    }

    fn matching_query_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<InternalQuad<TermCow<'a>>>> + use<'a, 'source, G> {
        let facts = self
            .facts
            .map(|facts| facts.matching_query_quads(subject, predicate, object, graph));
        self.source
            .matching_query_quads(subject, predicate, object, graph)
            .chain(facts.into_iter().flatten())
    }

    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        self.source.named_graphs()
    }

    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        self.source.contains_named_graph(graph)
    }

    fn has_named_graphs(&self) -> Result<bool> {
        self.source.has_named_graphs()
    }
}
