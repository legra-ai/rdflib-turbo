//! Which RDF descriptions a validation run needs, in evaluation order.

use super::*;

/// The descriptions that pySHACL renders while it evaluates.
///
/// pySHACL describes every result when it finds it, also results that a logical
/// or qualified constraint discards afterwards, and reuses each finished
/// blank-node description for the rest of the run. Only the first occurrence of
/// a description can change a later one, so the log keeps only those.
#[derive(Default)]
pub(super) struct DescriptionLog {
    // bounded: one outline per distinct result kind of a compiled shape.
    outlines: Vec<Violation>,
    kinds: HashMap<usize, Vec<(NamedNode, Option<Term>)>>,
    // bounded: each blank node that a result reports, once.
    nodes: Vec<BlankNode>,
    known: HashSet<BlankNode>,
}

impl DescriptionLog {
    pub(super) fn record(&mut self, result: &Violation) {
        if result.extension_text.is_some() {
            // The host has already described this result itself.
            return;
        }
        let kinds = self.kinds.entry(result.shape).or_default();
        if !kinds.iter().any(|(component, source)| {
            component == &result.component && source == &result.source_constraint
        }) {
            kinds.push((result.component.clone(), result.source_constraint.clone()));
            self.outlines.push(result.outline());
        }
        if matches!(result.data_description, DataDescription::Identity) {
            return;
        }
        let (focus, value) = (Some(&result.focus), result.value.as_ref());
        let terms = if result.names_value_first() {
            [value, focus]
        } else {
            [focus, value]
        };
        for term in terms.into_iter().flatten() {
            if let Term::BlankNode(node) = term
                && !self.known.contains(node)
            {
                self.known.insert(node.clone());
                self.nodes.push(node.clone());
            }
        }
    }

    /// Render the logged descriptions, so that `display` can reuse them.
    pub(super) fn replay(
        self,
        shapes: &CompiledShapes,
        display: &crate::display::Display<'_, impl GraphRead + ?Sized, impl GraphRead + ?Sized>,
    ) {
        // A description that fails is not kept. If a reported result needs it,
        // rendering that result returns the error; a discarded result has none.
        for outline in self.outlines {
            let _ = shapes.describe_outline(outline, display);
        }
        for node in self.nodes {
            let _ = display.retain_data(node);
        }
    }
}

impl Violation {
    /// This result without its data: what it says about the shapes graph.
    fn outline(&self) -> Self {
        let absent = Term::from(iri(RDF, "nil"));
        Self {
            shape: self.shape,
            focus: absent.clone(),
            component: self.component.clone(),
            message: self.message.clone(),
            value: self.value.as_ref().map(|_| absent),
            path: self.path.clone(),
            details: Vec::new(),
            data_description: DataDescription::Expanded,
            source_constraint: self.source_constraint.clone(),
            messages: self.messages.clone(),
            comparison: self.comparison.clone(),
            observed_terms: None,
            extension_text: None,
        }
    }

    /// Whether pySHACL's default message describes the value before the focus.
    fn names_value_first(&self) -> bool {
        self.messages.is_none()
            && matches!(
                self.component.as_str().strip_prefix(SH),
                Some(
                    "NotConstraintComponent"
                        | "AndConstraintComponent"
                        | "OrConstraintComponent"
                        | "XoneConstraintComponent"
                        | "InConstraintComponent"
                )
            )
    }
}

impl CompiledShapes {
    /// Describe the shapes-graph terms of one result in pySHACL's order.
    fn describe_outline(
        &self,
        mut outline: Violation,
        display: &crate::display::Display<'_, impl GraphRead + ?Sized, impl GraphRead + ?Sized>,
    ) -> Result<()> {
        self.result_messages(&mut outline, display)?;
        display.term(&self.shapes[outline.shape].node, true)?;
        if let Some(path) = outline.printed_path() {
            display.term(path, true)?;
        }
        if let Some(source) = &outline.source_constraint {
            display.term(source, true)?;
        }
        Ok(())
    }
}
