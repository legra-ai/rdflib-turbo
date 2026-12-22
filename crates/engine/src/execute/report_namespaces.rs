//! Report prefixes bound the way RDFLib's `NamespaceManager.bind(prefix, namespace,
//! override=False, replace=False)` binds them, which pySHACL's `stringify_node` uses
//! for its `sh` default.

/// One graph's `(prefix, namespace)` bindings, at most one prefix per namespace.
pub(super) struct ReportNamespaces(Vec<(String, String)>);

impl ReportNamespaces {
    pub(super) fn new(bindings: Vec<(String, String)>) -> Self {
        Self(bindings)
    }

    /// Bind a default without displacing the caller's bindings: a namespace that
    /// already has a prefix keeps it, and a prefix taken by another namespace is
    /// numbered (`sh1`, `sh2`, …) as RDFLib does.
    pub(super) fn bind_default(&mut self, prefix: &str, namespace: &str) {
        if self.0.iter().any(|(_, bound)| bound == namespace) {
            return;
        }
        let taken = |candidate: &str| self.0.iter().any(|(bound, _)| bound == candidate);
        let chosen = if taken(prefix) {
            (1..)
                .map(|number| format!("{prefix}{number}"))
                .find(|candidate| !taken(candidate))
                .expect("an unbounded counter yields a free prefix")
        } else {
            prefix.to_owned()
        };
        self.0.push((chosen, namespace.to_owned()));
    }

    pub(super) fn into_bindings(self) -> Vec<(String, String)> {
        self.0
    }
}
