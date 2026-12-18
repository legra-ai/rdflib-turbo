use std::sync::{Arc, Mutex};

use oxigraph::io::RdfFormat;
use oxigraph::model::*;

use crate::{
    CompiledShapes, Error, ExtensionGraph, ExtensionHost, ExtensionResult, Extensions, Options,
    Result, parse_dataset,
};

const PREFIXES: &str = "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <urn:ex:> . ";

/// A scripted host recording every call it receives.
#[derive(Default)]
struct Host {
    calls: Mutex<Vec<String>>,
    function_result: Option<Term>,
    fail: bool,
}

impl Host {
    fn record(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

fn named(term: &Term) -> &str {
    match term {
        Term::NamedNode(node) => node.as_str(),
        _ => "_",
    }
}

impl ExtensionHost for Host {
    fn function(&self, name: &NamedNode) -> Result<Option<Vec<bool>>> {
        self.record(format!("function {}", name.as_str()));
        Ok((name.as_str() == "urn:ex:f").then(|| vec![false, true]))
    }

    fn call_function(
        &self,
        data: &dyn ExtensionGraph,
        name: &NamedNode,
        arguments: &[Option<Term>],
    ) -> Result<Option<Term>> {
        let mut quads = 0;
        data.visit_quads(&mut |_| {
            quads += 1;
            Ok(())
        })?;
        self.record(format!(
            "call {} {} {:?}",
            name.as_str(),
            quads,
            arguments
                .iter()
                .map(|a| a.as_ref().map(named))
                .collect::<Vec<_>>()
        ));
        if self.fail {
            return Err(Error::Extension);
        }
        Ok(self.function_result.clone())
    }

    fn targets(
        &self,
        _data: &dyn ExtensionGraph,
        shape: &Term,
        declaration: &Term,
    ) -> Result<Option<Vec<Term>>> {
        self.record(format!("targets {}", named(shape)));
        Ok((!matches!(declaration, Term::NamedNode(_)))
            .then(|| vec![NamedNode::new_unchecked("urn:ex:a").into()]))
    }

    fn constrains(&self, shape: &Term) -> Result<bool> {
        self.record(format!("constrains {}", named(shape)));
        Ok(named(shape) == "urn:ex:Checked")
    }

    fn validate(
        &self,
        _data: &dyn ExtensionGraph,
        shape: &Term,
        focus_values: &[(Term, Vec<Term>)],
    ) -> Result<Vec<ExtensionResult>> {
        self.record(format!("validate {} {}", named(shape), focus_values.len()));
        Ok(focus_values
            .iter()
            .map(|(focus, values)| ExtensionResult {
                focus: focus.clone(),
                component: NamedNode::new_unchecked("urn:ex:Component"),
                value: values.first().cloned(),
                path: None,
                source_constraint: None,
                messages: vec![Literal::new_simple_literal("host says no").into()],
                text: "Constraint Violation in Host\n".into(),
            })
            .collect())
    }

    fn rule(
        &self,
        _data: &dyn ExtensionGraph,
        _shape: &Term,
        _rule: &Term,
        focus: &Term,
    ) -> Result<Option<Vec<Triple>>> {
        let Term::NamedNode(focus) = focus else {
            return Ok(None);
        };
        Ok(Some(vec![Triple::new(
            focus.clone(),
            NamedNode::new_unchecked("urn:ex:derived"),
            Literal::from(true),
        )]))
    }
}

fn program(body: &str, advanced: bool) -> CompiledShapes {
    let source = crate::IndexedShapesSource::parse_graph(
        &format!("{PREFIXES}{body}"),
        RdfFormat::Turtle,
        None,
    )
    .unwrap();
    CompiledShapes::compile(source, advanced).unwrap()
}

fn data() -> Dataset {
    parse_dataset(
        "<urn:ex:a> <urn:ex:p> <urn:ex:b> .\n<urn:ex:b> <urn:ex:p> <urn:ex:c> .\n",
        RdfFormat::NTriples,
        None,
    )
    .unwrap()
}

fn options(host: &Arc<Host>) -> Options {
    Options {
        extensions: Some(Extensions(host.clone())),
        ..Options::default()
    }
}

#[test]
fn programs_without_extensions_never_call_a_host_they_are_not_given() {
    let compiled = program(
        "ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:minCount 1 ] .",
        true,
    );
    assert!(!compiled.uses_extensions());
    assert!(
        compiled
            .validate(&mut data(), Options::default())
            .unwrap()
            .conforms
    );
}

#[test]
fn extension_vocabulary_compiles_but_refuses_validation_without_a_host() {
    for (body, advanced) in [
        ("ex:f a sh:SHACLFunction .", true),
        ("ex:f a sh:JSFunction .", true),
        ("ex:f a sh:JSFunction .", false),
        ("ex:S sh:targetNode ex:a ; sh:js [] .", true),
        ("ex:S sh:targetNode ex:a ; sh:rule [ a sh:JSRule ] .", true),
        (
            "ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path <http://example.org/q> ] . \
             ex:S sh:targetNode ex:a ; <http://example.org/q> true .",
            false,
        ),
        (
            "ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path <http://example.org/q> ] ; \
             sh:validator [ a sh:JSValidator ; sh:jsFunctionName \"f\" ] . \
             ex:S sh:targetNode ex:a ; <http://example.org/q> true .",
            false,
        ),
    ] {
        let compiled = program(body, advanced);
        assert!(compiled.uses_extensions(), "{body}");
        assert!(
            matches!(
                compiled.validate(&mut data(), Options::default()),
                Err(Error::Unsupported(_))
            ),
            "{body}"
        );
        let host = Arc::new(Host::default());
        compiled.validate(&mut data(), options(&host)).unwrap();
    }
}

#[test]
fn host_functions_are_called_from_node_expressions_with_absent_optionals() {
    let compiled = program(
        "ex:S sh:targetNode ex:a ; sh:expression [ ex:f ( sh:this [ sh:path ex:none ] ) ] .",
        true,
    );
    assert!(compiled.uses_extensions());
    let host = Arc::new(Host {
        function_result: Some(Literal::from(true).into()),
        ..Host::default()
    });
    let report = compiled.validate(&mut data(), options(&host)).unwrap();
    assert!(report.conforms);
    assert!(
        host.calls()
            .contains(&"call urn:ex:f 2 [Some(\"urn:ex:a\"), None]".to_owned()),
        "{:?}",
        host.calls()
    );
    let host = Arc::new(Host {
        function_result: Some(Literal::from(false).into()),
        ..Host::default()
    });
    assert!(
        !compiled
            .validate(&mut data(), options(&host))
            .unwrap()
            .conforms
    );
}

#[test]
fn unclaimed_function_expressions_fail_like_the_reference() {
    let compiled = program(
        "ex:S sh:targetNode ex:a ; sh:expression [ ex:g ( sh:this ) ] .",
        true,
    );
    let host = Arc::new(Host::default());
    let Err(Error::Runtime(message)) = compiled.validate(&mut data(), options(&host)) else {
        panic!("unclaimed function must fail");
    };
    assert_eq!(
        message,
        "The SHACLFunction urn:ex:g was not defined in this SHACL Shapes file."
    );
}

#[test]
fn host_function_errors_stop_validation() {
    let compiled = program(
        "ex:S sh:targetNode ex:a ; sh:expression [ ex:f ( sh:this ) ] .",
        true,
    );
    let host = Arc::new(Host {
        fail: true,
        ..Host::default()
    });
    assert!(matches!(
        compiled.validate(&mut data(), options(&host)),
        Err(Error::Extension)
    ));
}

#[test]
fn host_functions_are_called_from_sparql() {
    let compiled = program(
        "ex:f a sh:JSFunction . ex:S sh:targetNode ex:a ; sh:sparql [ sh:select \"SELECT $this WHERE { FILTER(!<urn:ex:f>($this, 1)) }\" ] .",
        true,
    );
    let host = Arc::new(Host {
        function_result: Some(Literal::from(true).into()),
        ..Host::default()
    });
    assert!(
        compiled
            .validate(&mut data(), options(&host))
            .unwrap()
            .conforms
    );
    assert!(
        host.calls().iter().any(|c| c.starts_with("call urn:ex:f")),
        "{:?}",
        host.calls()
    );
}

#[test]
fn host_targets_replace_unresolved_target_declarations() {
    let compiled = program(
        "ex:S sh:target [ a ex:CustomTarget ] ; sh:property [ sh:path ex:missing ; sh:minCount 1 ] .",
        true,
    );
    assert!(compiled.uses_extensions());
    assert!(matches!(
        compiled.validate(&mut data(), Options::default()),
        Err(Error::Unsupported(_))
    ));
    let host = Arc::new(Host::default());
    let report = compiled.validate(&mut data(), options(&host)).unwrap();
    assert!(!report.conforms);
    assert!(
        report.text.contains("Focus Node: <urn:ex:a>"),
        "{}",
        report.text
    );
}

#[test]
fn host_constraints_follow_native_constraints_for_the_focus_batch() {
    let compiled = program(
        "ex:Checked sh:targetSubjectsOf ex:p ; sh:path ex:p . ex:Plain sh:targetNode ex:a .",
        true,
    );
    let host = Arc::new(Host::default());
    let report = compiled.validate(&mut data(), options(&host)).unwrap();
    assert!(!report.conforms);
    assert!(
        host.calls()
            .contains(&"validate urn:ex:Checked 2".to_owned()),
        "{:?}",
        host.calls()
    );
    assert!(
        !host
            .calls()
            .iter()
            .any(|c| c.starts_with("validate urn:ex:Plain"))
    );
    assert!(
        report
            .text
            .contains("Results (2):\nConstraint Violation in Host\n")
    );
    let messages = report
        .graph
        .iter()
        .filter(|q| q.predicate.as_str() == "http://www.w3.org/ns/shacl#resultMessage")
        .count();
    assert_eq!(messages, 2);
}

#[test]
fn host_rules_add_their_triples_before_validation() {
    let compiled = program(
        "ex:S sh:targetNode ex:a ; sh:rule [ a sh:JSRule ] ; sh:property [ sh:path ex:derived ; sh:minCount 1 ] .",
        true,
    );
    let host = Arc::new(Host::default());
    let mut data = data();
    let report = compiled.validate(&mut data, options(&host)).unwrap();
    assert!(report.conforms, "{}", report.text);
}

#[test]
fn select_target_declarations_stay_native_with_a_host() {
    let compiled = program(
        "ex:f a sh:JSFunction . ex:S sh:target [ sh:select \"SELECT ?this WHERE { ?this ?p ?o }\" ] ; sh:property [ sh:path ex:missing ; sh:minCount 1 ] .",
        true,
    );
    let host = Arc::new(Host::default());
    let report = compiled.validate(&mut data(), options(&host)).unwrap();
    assert!(!report.conforms);
    assert!(
        !host.calls().iter().any(|c| c.starts_with("targets")),
        "{:?}",
        host.calls()
    );
}
