//! Calls into an extension host at the reference's extension points.
//!
//! Only a validation given a host reaches this module; each entry is guarded by
//! the host's presence or by compile-time extension declarations.
use super::*;
use crate::compile::Rule;
use crate::extensions::ExtensionGraphView;

/// The host and its per-shape answers, resolved once for one evaluation.
pub(super) struct Active {
    host: crate::Extensions,
    /// Whether each shape, by index, has host constraints.
    constrained: Vec<bool>,
    /// Constraints, by shape, with a validator in JavaScript that the host cannot run.
    unsupported: Vec<(usize, NamedNode)>,
}

impl Active {
    pub(super) fn host(&self) -> &crate::Extensions {
        &self.host
    }
}

impl CompiledShapes {
    /// Resolve `options`' host for an evaluation, or refuse a program that needs one.
    pub(super) fn activate_extensions(
        &self,
        options: &Options,
        evaluation: &mut Evaluation,
    ) -> Result<()> {
        let Some(host) = &options.extensions else {
            if let Some(requirement) = &self.extension_requirement {
                return Err(Error::Unsupported(requirement.clone()));
            }
            return Ok(());
        };
        let constrained = self
            .shapes
            .iter()
            .map(|shape| host.constrains(&shape.node))
            .collect::<Result<_>>()?;
        let mut unsupported = Vec::new();
        for (shape, component) in &self.javascript_constraints {
            if host
                .runs_validator(&self.shapes[*shape].node, component)?
                .is_none()
            {
                unsupported.push((*shape, component.clone()));
            }
        }
        evaluation.functions = self.functions.with_host(host, &self.extension_functions)?;
        evaluation.extensions = Some(Active {
            host: host.clone(),
            constrained,
            unsupported,
        });
        Ok(())
    }

    /// Native functions, with the host's for an evaluation that has one.
    pub(super) fn evaluation_functions(&self, evaluation: &Evaluation) -> Functions {
        if evaluation.extensions.is_some() {
            evaluation.functions.clone()
        } else {
            self.functions.clone()
        }
    }

    /// Add the focus nodes of `shape`'s extension targets. Returns the native
    /// target indices a host replaced.
    pub(super) fn extension_focus_nodes(
        &self,
        shape: &Shape,
        data: &(impl GraphRead + ?Sized),
        evaluation: &Evaluation,
        nodes: &mut HashSet<Term>,
    ) -> Result<Vec<usize>> {
        let mut replaced = Vec::new();
        for target in &shape.extension_targets {
            let claimed = match &evaluation.extensions {
                Some(active) => active.host.targets(
                    &ExtensionGraphView(data),
                    &shape.node,
                    &target.declaration,
                )?,
                None => None,
            };
            match (claimed, target.native) {
                (Some(found), native) => {
                    nodes.extend(found);
                    replaced.extend(native);
                }
                (None, Some(_)) => {}
                (None, None) => {
                    return Err(Error::Unsupported(format!(
                        "target type on {}",
                        target.declaration
                    )));
                }
            }
        }
        Ok(replaced)
    }

    /// Evaluate the host constraints of a shape for a batch of focus nodes,
    /// after its native constraints, as the reference does.
    pub(super) fn evaluate_extension_constraints(
        &self,
        index: usize,
        focus: &[Term],
        data: &(impl GraphRead + ?Sized),
        results: &mut Results<'_>,
        evaluation: &mut Evaluation,
    ) -> Result<()> {
        let Some(active) = &evaluation.extensions else {
            return Ok(());
        };
        if focus.is_empty() {
            return Ok(());
        }
        if let Some((_, component)) = active.unsupported.iter().find(|(shape, _)| *shape == index) {
            return Err(Error::Unsupported(format!(
                "Shape {}: component {component} has only a validator in JavaScript for this kind \
                 of shape, which this version of pyshacl-turbo cannot run",
                self.shapes[index].node
            )));
        }
        if !active.constrained[index] {
            return Ok(());
        }
        let host = active.host.clone();
        let shape = &self.shapes[index];
        let mut focus_values = Vec::with_capacity(focus.len());
        for node in focus {
            let values = match &shape.path {
                Some(path) => evaluation.values(path, data, node)?.to_vec(),
                None => vec![node.clone()],
            };
            focus_values.push((node.clone(), values));
        }
        for result in host.validate(&ExtensionGraphView(data), &shape.node, &focus_values)? {
            let mut violation = Violation::new(index, shape, &result.focus, "", None);
            violation.component = result.component;
            violation.value = result.value;
            violation.path = result.path;
            violation.source_constraint = result.source_constraint;
            violation.messages = Some(result.messages);
            violation.extension_text = Some(result.text.into_boxed_str());
            results.push(violation);
        }
        Ok(())
    }

    /// The triples a host rule constructs for one focus node.
    pub(super) fn extension_rule(
        &self,
        shape: &Shape,
        rule: &Rule,
        focus: &Term,
        data: &(impl GraphRead + ?Sized),
        evaluation: &Evaluation,
    ) -> Result<Vec<GeneralizedTriple>> {
        let claimed = match &evaluation.extensions {
            Some(active) => {
                active
                    .host
                    .rule(&ExtensionGraphView(data), &shape.node, &rule.node, focus)?
            }
            None => None,
        };
        let triples =
            claimed.ok_or_else(|| Error::Unsupported(format!("rule type on {}", rule.node)))?;
        match triples
            .iter()
            .find(|triple| matches!(triple.subject, Term::Triple(_)))
        {
            Some(triple) => Err(Error::Invalid(format!(
                "Rule subject {} is not a resource",
                triple.subject
            ))),
            None => Ok(triples),
        }
    }
}
