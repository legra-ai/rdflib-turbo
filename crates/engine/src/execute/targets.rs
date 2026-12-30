use std::cmp::Ordering::{Greater, Less};

use super::*;

impl CompiledShapes {
    /// Whether active Core class targeting requires independent source authority.
    pub fn requires_selected_focus(&self) -> bool {
        self.shapes.iter().any(|shape| {
            !shape.deactivated
                && shape
                    .targets
                    .iter()
                    .any(|t| matches!(t, Target::Class(_) | Target::ImplicitClass(_)))
        })
    }

    /// Inspect targets using the same evaluator as validation and rules.
    /// The caller supplies the default-union view, reusable across calls.
    pub fn shape_focus_nodes(
        &self,
        node: &str,
        data: &(impl GraphRead + ?Sized),
        advanced: bool,
        registered: Option<&crate::RegisteredFunctions>,
    ) -> Result<Vec<Term>> {
        let shape = self
            .shapes
            .iter()
            .find(|shape| shape.node.to_string() == node)
            .ok_or_else(|| Error::Invalid(format!("Unknown shape: {node}")))?;
        self.focus_nodes_with_advanced(shape, data, advanced, &mut self.inspection(registered))
    }

    /// The state for a question about targets, outside a validation.
    fn inspection(&self, registered: Option<&crate::RegisteredFunctions>) -> Evaluation {
        let mut evaluation = Evaluation::new(15);
        evaluation.functions = self.functions.with_registered(registered);
        evaluation
    }

    pub(super) fn focus_nodes(
        &self,
        shape: &Shape,
        data: &(impl GraphRead + ?Sized),
        evaluation: &mut Evaluation,
    ) -> Result<Vec<Term>> {
        self.focus_nodes_with_advanced(shape, data, true, evaluation)
    }

    /// Reverse declared targets for active node shapes. Data is a reusable
    /// default-union view. Skipped shapes are never evaluated.
    pub fn targeting_index(
        &self,
        data: &(impl GraphRead + ?Sized),
        skip: &HashSet<Term>,
        registered: Option<&crate::RegisteredFunctions>,
    ) -> Result<HashMap<Term, Vec<Term>>> {
        let mut evaluation = self.inspection(registered);
        let mut index: HashMap<Term, Vec<Term>> = HashMap::new();
        for shape in &self.shapes {
            if shape.deactivated || shape.path.is_some() || skip.contains(&shape.node) {
                continue;
            }
            for node in self.focus_nodes(shape, data, &mut evaluation)? {
                index.entry(node).or_default().push(shape.node.clone());
            }
        }
        for shapes in index.values_mut() {
            shapes.sort_by(focus_node_order);
        }
        Ok(index)
    }

    pub(super) fn focus_nodes_with_advanced(
        &self,
        shape: &Shape,
        data: &(impl GraphRead + ?Sized),
        advanced: bool,
        evaluation: &mut Evaluation,
    ) -> Result<Vec<Term>> {
        let mut nodes = HashSet::new();
        let replaced = if advanced && !shape.extension_targets.is_empty() {
            self.extension_focus_nodes(shape, data, evaluation, &mut nodes)?
        } else {
            Vec::new()
        };
        for (index, target) in crate::SelectedTargetsRef::new(&shape.targets)
            .native_targets()
            .iter()
            .enumerate()
        {
            if replaced.contains(&index) {
                continue;
            }
            match target {
                Target::Node(node) => {
                    nodes.insert(node.clone());
                }
                Target::Class(class) | Target::ImplicitClass(class) => {
                    nodes.extend(evaluation.targets(data, class)?);
                }
                Target::Subjects(predicate) => {
                    nodes.extend(subjects(data, predicate, None)?);
                }
                Target::Objects(predicate) => {
                    for quad in data.matching_quads(
                        None,
                        Some(predicate.as_ref().into()),
                        None,
                        Some(GraphNameRef::DefaultGraph),
                    ) {
                        nodes.insert(quad?.object);
                    }
                }
                Target::Sparql { query, bindings } => {
                    if !advanced {
                        continue;
                    }
                    self.visit_sparql_target(query, bindings, data, evaluation, |node| {
                        nodes.insert(node.clone());
                    })?;
                }
            }
        }
        let mut nodes: Vec<_> = nodes.into_iter().collect();
        nodes.sort_by(focus_node_order);
        Ok(nodes)
    }

    pub(super) fn visit_sparql_target(
        &self,
        query: &crate::functions::NativeQuery,
        bindings: &[(Variable, Term)],
        data: &(impl GraphRead + ?Sized),
        evaluation: &Evaluation,
        mut visit: impl FnMut(&Term),
    ) -> Result<()> {
        let mut evaluation = query
            .prepare(&evaluation.functions)
            .on_queryable_dataset(data);
        for (variable, value) in bindings {
            evaluation = evaluation.substitute_variable(variable.clone(), value.clone());
        }
        let QueryResults::Solutions(solutions) = evaluation.execute()? else {
            return Err(Error::Invalid(
                "SPARQL target did not return SELECT results".into(),
            ));
        };
        if !solutions.variables().iter().any(|v| v.as_str() == "this") {
            return Err(Error::Invalid("SPARQL target must project ?this".into()));
        }
        for solution in solutions {
            let solution = solution?;
            // A row without a value for ?this names no focus node, as in pySHACL.
            if let Some(node) = solution.get("this") {
                visit(node);
            }
        }
        Ok(())
    }

    pub(super) fn selected_focus_nodes(
        &self,
        shape: &Shape,
        data: &(impl GraphRead + ?Sized),
        options: &Options,
        evaluation: &mut Evaluation,
    ) -> Result<Vec<Term>> {
        if !options.use_shapes.is_empty() && !options.focus_nodes.is_empty() {
            return Ok(options.focus_nodes.clone());
        }
        let mut nodes = self.focus_nodes(shape, data, evaluation)?;
        if !options.focus_nodes.is_empty() {
            nodes.retain(|node| options.focus_nodes.contains(node));
        }
        Ok(nodes)
    }
}

/// Compare the existing RDF display keys without repeatedly rendering identifiers.
fn focus_node_order(left: &Term, right: &Term) -> std::cmp::Ordering {
    match (left, right) {
        (Term::NamedNode(left), Term::NamedNode(right)) => {
            // Include the virtual closing delimiter: <urn:a0> sorts before <urn:a>.
            let left = left.as_str().as_bytes();
            let right = right.as_str().as_bytes();
            let common = left.len().min(right.len());
            match left[..common].cmp(&right[..common]) {
                std::cmp::Ordering::Equal => match left.len().cmp(&right.len()) {
                    Less => match b'>'.cmp(&right[common]) {
                        std::cmp::Ordering::Equal => Less,
                        ordering => ordering,
                    },
                    Greater => match left[common].cmp(&b'>') {
                        std::cmp::Ordering::Equal => Greater,
                        ordering => ordering,
                    },
                    std::cmp::Ordering::Equal => std::cmp::Ordering::Equal,
                },
                ordering => ordering,
            }
        }
        (Term::BlankNode(left), Term::BlankNode(right)) => left.as_str().cmp(right.as_str()),
        (Term::Literal(left), Term::Literal(right)) => left.as_ref().cmp_display(right.as_ref()),
        (Term::Triple(left), Term::Triple(right)) => left.to_string().cmp(&right.to_string()),
        // The display prefixes are respectively a quote, '<', '<<(' and '_:'.
        (Term::Literal(_), _)
        | (Term::NamedNode(_), Term::BlankNode(_) | Term::Triple(_))
        | (Term::Triple(_), Term::BlankNode(_)) => Less,
        (_, Term::Literal(_))
        | (Term::BlankNode(_) | Term::Triple(_), Term::NamedNode(_))
        | (Term::BlankNode(_), Term::Triple(_)) => Greater,
    }
}

#[cfg(test)]
#[path = "targets_order_tests.rs"]
mod order_tests;
