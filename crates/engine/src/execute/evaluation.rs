use super::traversal_cache::{BoundedCache, CacheLimits};
use super::*;

/// Path values per (path, focus): each entry is used by one focus node.
const PATH_VALUE_LIMITS: CacheLimits = CacheLimits::new(1024, 32768);
/// Membership per (value, class): reused by every focus node sharing a value.
const MEMBERSHIP_LIMITS: CacheLimits = CacheLimits::new(16384, 16384);
/// Instances per target class.
const CLASS_TARGET_LIMITS: CacheLimits = CacheLimits::new(1024, 32768);

impl Evaluation {
    pub(super) fn new(max_depth: usize) -> Self {
        Self {
            strict_recursion: false,
            allowed_severities: (false, false),
            path_values: BoundedCache::new(PATH_VALUE_LIMITS),
            memberships: BoundedCache::new(MEMBERSHIP_LIMITS),
            class_memberships: super::class_membership::ClassMemberships::new(),
            class_targets: BoundedCache::new(CLASS_TARGET_LIMITS),
            closures: super::path_closure::ClosureMemos::new(),
            functions: Functions::default(),
            path: Vec::new(),
            max_depth,
            warnings: Vec::new(),
            batch: None,
            comparison: crate::CoreComparisonPolicy::default(),
            extensions: None,
            abort: None,
        }
    }

    pub(super) fn clear_traversals(&mut self) {
        self.path_values.clear();
        self.memberships.clear();
        self.class_memberships.clear();
        self.class_targets.clear();
        self.closures.clear();
    }

    pub(super) fn values(
        &mut self,
        path: &Path,
        data: &(impl GraphRead + ?Sized),
        focus: &Term,
    ) -> Result<crate::observed_values::ObservedValues> {
        if let Path::Predicate(predicate) = path {
            return crate::observed_values::ObservedValues::predicate(data, focus, predicate);
        }
        if let Some(values) = self.closures.values(path, data, focus)? {
            return Ok(crate::observed_values::ObservedValues::lexical(values));
        }
        let key = (path.clone(), focus.clone());
        if let Some(values) = self.path_values.get(&key) {
            return Ok(crate::observed_values::ObservedValues::lexical(
                values.clone(),
            ));
        }
        let values = path.values(data, focus)?;
        let terms = values.len();
        self.path_values.insert(key, values.clone(), terms);
        Ok(crate::observed_values::ObservedValues::lexical(values))
    }

    pub(super) fn is_instance(
        &mut self,
        data: &(impl GraphRead + ?Sized),
        value: &Term,
        class: &Term,
    ) -> Result<bool> {
        self.class_memberships
            .has_instance(data, value, class, &mut self.memberships)
    }

    pub(super) fn targets(
        &mut self,
        data: &(impl GraphRead + ?Sized),
        class: &Term,
    ) -> Result<HashSet<Term>> {
        if let Some(nodes) = self.class_targets.get(class) {
            return Ok(nodes.clone());
        }
        let nodes = instances(data, class)?;
        let terms = nodes.len();
        self.class_targets
            .insert(class.clone(), nodes.clone(), terms);
        Ok(nodes)
    }

    pub(super) fn describe_path(
        &self,
        shapes: &[Shape],
        current: Option<EvaluationStep>,
    ) -> String {
        self.path
            .iter()
            .copied()
            .chain(current)
            .map(|step| format!("{} -> {}", shapes[step.shape].node, step.component))
            .collect::<Vec<_>>()
            .join(" -> ")
    }

    /// Match pySHACL's recursion_triggers: shape/constraint edges, not RDF nodes.
    pub(super) fn skip_recursive(
        &mut self,
        shape: usize,
        component: &'static str,
        target: usize,
        shapes: &[Shape],
    ) -> bool {
        if self.strict_recursion {
            return false;
        }
        let alternating = self.path.last().is_some_and(|previous| {
            matches!(
                (previous.component, component),
                ("NodeConstraintComponent", "PropertyConstraintComponent")
                    | ("PropertyConstraintComponent", "NodeConstraintComponent")
            )
        });
        let depth = self.path.len() + 1;
        if depth < if alternating { 6 } else { 3 } {
            return false;
        }
        let recursive = self.path.iter().enumerate().any(|(i, step)| {
            step.shape == shape
                && step.component == component
                && self.path.get(i + 1).map_or(shape, |next| next.shape) == target
        });
        if recursive {
            let path = self.describe_path(shapes, Some(EvaluationStep { shape, component }));
            self.warnings.push(format!(
                "Warning, A Recursive Shape was detected executing a recursive validation sequence {} levels deep. Backing out.\n{path}\nFor reference, see https://www.w3.org/TR/shacl/#shapes-recursion",
                depth * 2
            ));
        }
        recursive
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static MEMBERSHIP_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn is_instance(
    data: &(impl GraphRead + ?Sized),
    value: &Term,
    class: &Term,
) -> Result<bool> {
    let mut pending = objects(data, value, &iri(RDF, "type"))?;
    let mut seen = HashSet::new();
    while let Some(current) = pending.pop() {
        if &current == class {
            return Ok(true);
        }
        if seen.insert(current.clone()) {
            pending.extend(objects(data, &current, &iri(RDFS, "subClassOf"))?);
        }
    }
    Ok(false)
}
