//! Private rule additions over a borrowed source; never copy the base relation.
use crate::graph_write::GraphWrite;
use crate::{Error, GraphRead, Result};
use oxigraph::model::*;

pub(crate) struct RuleDelta<'a, G: GraphRead + ?Sized> {
    source: &'a G,
    // Allocated by the first new rule fact: reads of a relation without
    // additions never set up a lookup in an empty dataset.
    additions: Option<Dataset>,
}

impl<'a, G: GraphRead + ?Sized> RuleDelta<'a, G> {
    pub fn into_additions(self) -> Dataset {
        self.additions.unwrap_or_default()
    }

    fn has_additions(&self) -> bool {
        self.additions
            .as_ref()
            .is_some_and(|additions| !additions.is_empty())
    }

    pub fn new(source: &'a G) -> Self {
        Self {
            source,
            additions: None,
        }
    }
}

impl<G: GraphRead + ?Sized> GraphWrite for RuleDelta<'_, G> {
    fn insert_quad(&mut self, quad: QuadRef<'_>) -> Result<bool> {
        if !quad.graph_name.is_default_graph() {
            return Err(Error::Invalid(
                "Rule additions must use the default graph".into(),
            ));
        }
        if self
            .source
            .matching_quads(
                Some(quad.subject.into()),
                Some(quad.predicate.into()),
                Some(quad.object),
                Some(quad.graph_name),
            )
            .next()
            .transpose()?
            .is_some()
        {
            return Ok(false);
        }
        Ok(self.additions.get_or_insert_default().insert(quad))
    }

    fn take_back(&mut self, quad: QuadRef<'_>) -> Result<()> {
        if let Some(additions) = &mut self.additions {
            additions.remove(quad);
        }
        Ok(())
    }
}

impl<'source, G: GraphRead + ?Sized> GraphRead for RuleDelta<'source, G> {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        // Source callbacks describe the base, not a relation enlarged by rules.
        if !self.has_additions() {
            self.source.selected_focus_source()
        } else {
            None
        }
    }
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        if !self.has_additions() {
            self.source.selected_value_source()
        } else {
            None
        }
    }

    fn boolean_object_state(
        &self,
        row: &oxigraph::model::GeneralizedQuad,
    ) -> crate::Result<Option<crate::BuiltinBooleanState>> {
        self.source.boolean_object_state(row)
    }

    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, 'source, G> {
        let additions = self
            .additions
            .as_ref()
            .filter(|additions| !additions.is_empty())
            .map(|additions| additions.matching_quads(subject, predicate, object, graph));
        self.source
            .matching_quads(subject, predicate, object, graph)
            .chain(additions.into_iter().flatten())
    }

    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        self.source.named_graphs()
    }

    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        self.source.contains_named_graph(graph)
    }

    fn has_named_graphs(&self) -> Result<bool> {
        // Rule additions are default-graph facts only.
        self.source.has_named_graphs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(o: &str) -> Quad {
        Quad::new(
            NamedNode::new_unchecked("urn:s"),
            NamedNode::new_unchecked("urn:p"),
            Literal::new_simple_literal(o),
            GraphName::DefaultGraph,
        )
    }

    fn objects(delta: &RuleDelta<'_, Dataset>) -> Vec<Term> {
        let mut values: Vec<_> = delta
            .matching_quads(None, None, None, Some(GraphNameRef::DefaultGraph))
            .map(|row| row.unwrap().object)
            .collect();
        values.sort_by_key(ToString::to_string);
        values
    }

    #[test]
    fn delta_allocates_additions_only_for_a_new_fact() {
        let source: Dataset = [quad("a")].into_iter().collect();
        let mut delta = RuleDelta::new(&source);
        assert!(delta.additions.is_none());
        delta.take_back(quad("a").as_ref()).unwrap();
        assert_eq!(objects(&delta), [Literal::new_simple_literal("a").into()]);
        assert!(!delta.insert_quad(quad("a").as_ref()).unwrap());
        assert!(
            delta.additions.is_none(),
            "an existing fact allocates nothing"
        );
        assert!(delta.insert_quad(quad("b").as_ref()).unwrap());
        assert_eq!(
            objects(&delta),
            [
                Literal::new_simple_literal("a").into(),
                Literal::new_simple_literal("b").into()
            ]
        );
        // Only what was added can go again, not what the source has.
        delta.take_back(quad("a").as_ref()).unwrap();
        assert_eq!(objects(&delta).len(), 2);
        delta.take_back(quad("b").as_ref()).unwrap();
        assert_eq!(objects(&delta), [Literal::new_simple_literal("a").into()]);
        assert!(!delta.has_additions());
        assert!(delta.insert_quad(quad("b").as_ref()).unwrap());
        assert_eq!(delta.into_additions().len(), 1);
        assert!(RuleDelta::new(&source).into_additions().is_empty());
    }
}
