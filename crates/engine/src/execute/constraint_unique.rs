//! Exact property-set uniqueness over the shape's declared target domain.
use super::*;

impl CompiledShapes {
    pub(super) fn unique_values_conflict(
        &self,
        index: usize,
        value: &Term,
        properties: &[NamedNode],
        data: &(impl GraphRead + ?Sized),
        evaluation: &mut Evaluation,
    ) -> Result<bool> {
        let keys = properties
            .iter()
            .map(|property| {
                objects(data, value, property)
                    .map(|values| values.into_iter().collect::<HashSet<_>>())
            })
            .collect::<Result<Vec<_>>>()?;
        let Some((seed, values)) = properties
            .iter()
            .zip(&keys)
            .filter(|(_, values)| !values.is_empty())
            .min_by_key(|(_, values)| values.len())
        else {
            return Ok(false);
        };
        let seed_value = values.iter().next().expect("nonempty unique-value seed");
        // An indexed bound property/object scan finds possible collisions. Do
        // not build a second target universe or an index of the entire data.
        for quad in data.matching_quads(
            None,
            Some(seed.as_ref().into()),
            Some(seed_value.as_ref()),
            Some(GraphNameRef::DefaultGraph),
        ) {
            let other = quad?.subject;
            if &other == value {
                continue;
            }
            let mut same = true;
            for (property, expected) in properties.iter().zip(&keys) {
                let actual = objects(data, &other, property)?
                    .into_iter()
                    .collect::<HashSet<_>>();
                if &actual != expected {
                    same = false;
                    break;
                }
            }
            if same
                && self.declared_target_contains(&self.shapes[index], &other, data, evaluation)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn declared_target_contains(
        &self,
        shape: &Shape,
        node: &Term,
        data: &(impl GraphRead + ?Sized),
        evaluation: &mut Evaluation,
    ) -> Result<bool> {
        let mut found = false;
        for target in crate::SelectedTargetsRef::new(&shape.targets).native_targets() {
            match target {
                Target::Node(target) => found |= target == node,
                Target::Class(class) | Target::ImplicitClass(class) => {
                    found |= evaluation.is_instance(data, node, class)?;
                }
                Target::Subjects(property) => {
                    for quad in data.matching_quads(
                        Some(node.as_ref()),
                        Some(property.as_ref().into()),
                        None,
                        Some(GraphNameRef::DefaultGraph),
                    ) {
                        quad?;
                        found = true;
                    }
                }
                Target::Objects(property) => {
                    for quad in data.matching_quads(
                        None,
                        Some(property.as_ref().into()),
                        Some(node.as_ref()),
                        Some(GraphNameRef::DefaultGraph),
                    ) {
                        quad?;
                        found = true;
                    }
                }
                Target::Sparql { query, bindings } => {
                    // Evaluate the original query, including LIMIT/OFFSET, then
                    // test its output; substituting ?this would change targets.
                    self.visit_sparql_target(query, bindings, data, evaluation, |target| {
                        found |= target == node;
                    })?;
                }
            }
        }
        Ok(found)
    }
}
