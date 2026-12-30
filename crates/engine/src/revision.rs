//! Source identity for the provider-owned engine and its semantic dependencies.
use sha2::{Digest, Sha256};

pub const FINGERPRINT_FORMAT: u8 = 2;

pub const SOURCES: &[(&str, &[u8])] = &[
    ("boolean_state.rs", include_bytes!("boolean_state.rs")),
    ("compile.rs", include_bytes!("compile.rs")),
    ("components.rs", include_bytes!("components.rs")),
    (
        "conditional_shapes.rs",
        include_bytes!("conditional_shapes.rs"),
    ),
    ("constraint_list.rs", include_bytes!("constraint_list.rs")),
    (
        "constraint_list_duration.rs",
        include_bytes!("constraint_list_duration.rs"),
    ),
    (
        "constraint_list_numbers.rs",
        include_bytes!("constraint_list_numbers.rs"),
    ),
    (
        "constraint_list_truthiness.rs",
        include_bytes!("constraint_list_truthiness.rs"),
    ),
    ("constraints.rs", include_bytes!("constraints.rs")),
    ("declaration.rs", include_bytes!("declaration.rs")),
    ("display.rs", include_bytes!("display.rs")),
    ("execute.rs", include_bytes!("execute.rs")),
    ("execute/backend.rs", include_bytes!("execute/backend.rs")),
    (
        "execute/class_membership.rs",
        include_bytes!("execute/class_membership.rs"),
    ),
    (
        "execute/constraint_advanced.rs",
        include_bytes!("execute/constraint_advanced.rs"),
    ),
    (
        "execute/constraint_list.rs",
        include_bytes!("execute/constraint_list.rs"),
    ),
    (
        "execute/constraint_relational.rs",
        include_bytes!("execute/constraint_relational.rs"),
    ),
    (
        "execute/constraint_scalar.rs",
        include_bytes!("execute/constraint_scalar.rs"),
    ),
    (
        "execute/constraint_unique.rs",
        include_bytes!("execute/constraint_unique.rs"),
    ),
    (
        "execute/constraints.rs",
        include_bytes!("execute/constraints.rs"),
    ),
    (
        "execute/data_list.rs",
        include_bytes!("execute/data_list.rs"),
    ),
    (
        "execute/description_log.rs",
        include_bytes!("execute/description_log.rs"),
    ),
    (
        "execute/evaluation.rs",
        include_bytes!("execute/evaluation.rs"),
    ),
    (
        "execute/extension.rs",
        include_bytes!("execute/extension.rs"),
    ),
    (
        "execute/path_closure.rs",
        include_bytes!("execute/path_closure.rs"),
    ),
    ("execute/report.rs", include_bytes!("execute/report.rs")),
    (
        "execute/report_generic.rs",
        include_bytes!("execute/report_generic.rs"),
    ),
    (
        "execute/report_namespaces.rs",
        include_bytes!("execute/report_namespaces.rs"),
    ),
    ("execute/results.rs", include_bytes!("execute/results.rs")),
    ("execute/rules.rs", include_bytes!("execute/rules.rs")),
    ("execute/targets.rs", include_bytes!("execute/targets.rs")),
    (
        "execute/traversal_cache.rs",
        include_bytes!("execute/traversal_cache.rs"),
    ),
    (
        "execute/validation.rs",
        include_bytes!("execute/validation.rs"),
    ),
    ("expression.rs", include_bytes!("expression.rs")),
    ("extensions.rs", include_bytes!("extensions.rs")),
    ("functions.rs", include_bytes!("functions.rs")),
    ("functions/given.rs", include_bytes!("functions/given.rs")),
    ("functions/query.rs", include_bytes!("functions/query.rs")),
    ("graph.rs", include_bytes!("graph.rs")),
    (
        "graph_query_views.rs",
        include_bytes!("graph_query_views.rs"),
    ),
    ("graph_read.rs", include_bytes!("graph_read.rs")),
    (
        "graph_read_generalized.rs",
        include_bytes!("graph_read_generalized.rs"),
    ),
    ("graph_views.rs", include_bytes!("graph_views.rs")),
    ("graph_write.rs", include_bytes!("graph_write.rs")),
    ("html_fragment.rs", include_bytes!("html_fragment.rs")),
    (
        "html_fragment/character_reference.rs",
        include_bytes!("html_fragment/character_reference.rs"),
    ),
    (
        "html_fragment/input.rs",
        include_bytes!("html_fragment/input.rs"),
    ),
    (
        "html_fragment/tokenizer.rs",
        include_bytes!("html_fragment/tokenizer.rs"),
    ),
    (
        "html_fragment/tokenizer/markup.rs",
        include_bytes!("html_fragment/tokenizer/markup.rs"),
    ),
    (
        "html_fragment/tokenizer/script.rs",
        include_bytes!("html_fragment/tokenizer/script.rs"),
    ),
    (
        "html_fragment/tokenizer/tag.rs",
        include_bytes!("html_fragment/tokenizer/tag.rs"),
    ),
    (
        "html_fragment/tree.rs",
        include_bytes!("html_fragment/tree.rs"),
    ),
    (
        "html_fragment/tree/element.rs",
        include_bytes!("html_fragment/tree/element.rs"),
    ),
    (
        "html_fragment/tree/foreign.rs",
        include_bytes!("html_fragment/tree/foreign.rs"),
    ),
    (
        "html_fragment/tree/in_body.rs",
        include_bytes!("html_fragment/tree/in_body.rs"),
    ),
    (
        "html_fragment/tree/in_body_end.rs",
        include_bytes!("html_fragment/tree/in_body_end.rs"),
    ),
    (
        "html_fragment/tree/in_select.rs",
        include_bytes!("html_fragment/tree/in_select.rs"),
    ),
    (
        "html_fragment/tree/in_table.rs",
        include_bytes!("html_fragment/tree/in_table.rs"),
    ),
    (
        "html_fragment/tree/stack.rs",
        include_bytes!("html_fragment/tree/stack.rs"),
    ),
    (
        "html_fragment/tree/table_rows.rs",
        include_bytes!("html_fragment/tree/table_rows.rs"),
    ),
    ("inference_rules.rs", include_bytes!("inference_rules.rs")),
    ("known_shapes.rs", include_bytes!("known_shapes.rs")),
    ("lib.rs", include_bytes!("lib.rs")),
    ("literal_facts.rs", include_bytes!("literal_facts.rs")),
    ("logical_order.rs", include_bytes!("logical_order.rs")),
    ("model.rs", include_bytes!("model.rs")),
    ("observed_values.rs", include_bytes!("observed_values.rs")),
    ("ontology.rs", include_bytes!("ontology.rs")),
    ("path.rs", include_bytes!("path.rs")),
    ("pattern.rs", include_bytes!("pattern.rs")),
    ("python_values.rs", include_bytes!("python_values.rs")),
    ("query_graph.rs", include_bytes!("query_graph.rs")),
    ("rdf11_store.rs", include_bytes!("rdf11_store.rs")),
    ("regex_policy.rs", include_bytes!("regex_policy.rs")),
    ("registered.rs", include_bytes!("registered.rs")),
    ("revision.rs", include_bytes!("revision.rs")),
    ("rule_delta.rs", include_bytes!("rule_delta.rs")),
    ("selected_focus.rs", include_bytes!("selected_focus.rs")),
    (
        "selected_focus_frame.rs",
        include_bytes!("selected_focus_frame.rs"),
    ),
    ("selected_values.rs", include_bytes!("selected_values.rs")),
    ("shape_selection.rs", include_bytes!("shape_selection.rs")),
    ("shapes_policy.rs", include_bytes!("shapes_policy.rs")),
    ("shapes_source.rs", include_bytes!("shapes_source.rs")),
    ("sparql.rs", include_bytes!("sparql.rs")),
    ("sparql_regex.rs", include_bytes!("sparql_regex.rs")),
    ("structural.rs", include_bytes!("structural.rs")),
    ("type_parameters.rs", include_bytes!("type_parameters.rs")),
    ("value.rs", include_bytes!("value.rs")),
    ("value/comparison.rs", include_bytes!("value/comparison.rs")),
    ("vocabulary.rs", include_bytes!("vocabulary.rs")),
];

fn update_source(digest: &mut Sha256, source: &[u8]) {
    for line in source.split_inclusive(|byte| *byte == b'\n') {
        if let Some(prefix) = line.strip_suffix(b"\r\n") {
            digest.update(prefix);
            digest.update(b"\n");
        } else {
            digest.update(line);
        }
    }
}

pub fn fingerprint() -> String {
    fingerprint_for_lock(include_bytes!("../../../Cargo.lock"))
}

fn fingerprint_for_lock(lock: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update([FINGERPRINT_FORMAT]);
    digest.update(b"owned-workspace-lock\0");
    update_source(&mut digest, lock);
    digest.update([0]);
    update_source(&mut digest, include_bytes!("../Cargo.toml"));
    for (name, source) in SOURCES {
        digest.update(name.as_bytes());
        digest.update([0]);
        update_source(&mut digest, source);
        digest.update([0]);
    }
    for (name, identity) in [
        ("oxigraph", oxigraph::implementation_fingerprint()),
        ("oxrdf", oxrdf::implementation_fingerprint()),
        ("oxsdatatypes", oxsdatatypes::implementation_fingerprint()),
        ("spargebra", spargebra::implementation_fingerprint()),
        ("sparopt", sparopt::implementation_fingerprint()),
        ("spareval", spareval::implementation_fingerprint()),
        ("fancy-regex", fancy_regex::implementation_fingerprint()),
    ] {
        digest.update(name.as_bytes());
        digest.update([0]);
        digest.update(identity.as_bytes());
        digest.update([0]);
    }
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn transport_line_endings_do_not_change_source_identity() {
        use sha2::{Digest, Sha256};
        let mut unix = Sha256::new();
        let mut windows = Sha256::new();
        super::update_source(&mut unix, b"first\nsecond\nlast\r");
        super::update_source(&mut windows, b"first\r\nsecond\r\nlast\r");
        assert_eq!(unix.finalize(), windows.finalize());
        let mut bare = Sha256::new();
        let mut empty = Sha256::new();
        super::update_source(&mut bare, b"\r");
        super::update_source(&mut empty, b"");
        assert_ne!(bare.finalize(), empty.finalize());
    }

    #[test]
    fn resolved_dependency_versions_are_part_of_the_engine_identity() {
        assert_ne!(
            super::fingerprint_for_lock(b"sdk = 6.5.20\n"),
            super::fingerprint_for_lock(b"sdk = 6.5.21\n"),
        );
        assert_eq!(
            super::fingerprint_for_lock(b"sdk = 6.5.20\n"),
            super::fingerprint_for_lock(b"sdk = 6.5.20\r\n"),
        );
    }

    #[test]
    fn fingerprint_covers_every_engine_implementation_file() {
        fn visit(root: &std::path::Path, directory: &std::path::Path, names: &mut Vec<String>) {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(root, &path, names);
                } else if path.extension().is_some_and(|value| value == "rs")
                    && !path
                        .file_name()
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .ends_with("_tests.rs")
                {
                    names.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_str()
                            .unwrap()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut names = Vec::new();
        visit(&root, &root, &mut names);
        names.sort();
        assert_eq!(
            names,
            super::SOURCES
                .iter()
                .map(|(name, _)| name.to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(super::fingerprint().len(), 64);
    }
}
