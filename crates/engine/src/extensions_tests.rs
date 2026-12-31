use std::sync::{Arc, Mutex};

use crate::RdfSyntax;
use oxigraph::model::*;

use crate::{
    CompiledShapes, Error, ExtensionGraph, ExtensionHost, ExtensionResult, Extensions, HostChanges,
    Options, Result, parse_dataset,
};

const PREFIXES: &str = "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <urn:ex:> . \
    @prefix xsd: <http://www.w3.org/2001/XMLSchema#> . ";

/// A scripted host recording every call it receives.
#[derive(Default)]
struct Host {
    calls: Mutex<Vec<String>>,
    function_result: Option<Term>,
    fail: bool,
    /// The answer to whether it runs a validator in JavaScript.
    javascript: Option<bool>,
    /// The subject of what its rule gives, instead of the focus node.
    rule_subject: Option<Term>,
    /// What its functions change in the data while one rule after the other runs.
    changes: Mutex<std::collections::VecDeque<HostChanges>>,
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

    fn take_changes(&self) -> Result<HostChanges> {
        Ok(self.changes.lock().unwrap().pop_front().unwrap_or_default())
    }

    fn runs_validator(&self, _shape: &Term, _component: &NamedNode) -> Result<Option<bool>> {
        Ok(self.javascript)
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
    ) -> Result<Option<Vec<GeneralizedTriple>>> {
        let Term::NamedNode(focus) = focus else {
            return Ok(None);
        };
        Ok(Some(vec![GeneralizedTriple {
            subject: self
                .rule_subject
                .clone()
                .unwrap_or_else(|| focus.clone().into()),
            predicate: NamedNode::new_unchecked("urn:ex:derived").into(),
            object: Literal::from(true).into(),
        }]))
    }
}

fn program(body: &str, advanced: bool) -> CompiledShapes {
    let source = crate::IndexedShapesSource::parse_graph(
        &format!("{PREFIXES}{body}"),
        RdfSyntax::Turtle,
        None,
    )
    .unwrap();
    CompiledShapes::compile(source, advanced).unwrap()
}

fn data() -> Dataset {
    parse_dataset(
        "<urn:ex:a> <urn:ex:p> <urn:ex:b> .\n<urn:ex:b> <urn:ex:p> <urn:ex:c> .\n",
        RdfSyntax::NTriples,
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

const ASK: &str = "[ a sh:SPARQLAskValidator ; sh:ask \"ASK { FILTER($value = 9) }\" ]";
const SELECT: &str = "[ a sh:SPARQLSelectValidator ; sh:select \"SELECT $this { $this ?p ?o }\" ]";
const SCRIPT: &str = "[ a sh:JSValidator ; sh:jsFunctionName \"f\" ]";
const APPLIED: &str = "ex:S sh:targetNode ex:a ; <http://example.org/c> 1 .";

fn component(validators: &str) -> String {
    format!(
        "ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path <http://example.org/c> ] {validators} . "
    )
}

/// DASH declares many functions, validators and target types in JavaScript.
#[test]
fn javascript_that_no_shape_uses_needs_no_host() {
    for body in [
        "ex:x a sh:JSLibrary ; sh:jsLibraryURL \"x\" .".to_owned(),
        "ex:x a sh:JSFunction ; sh:jsFunctionName \"f\" .".to_owned(),
        "ex:x a sh:JSFunction, sh:SPARQLFunction ; sh:ask \"ASK {}\" . ex:S sh:targetNode ex:a ; \
         sh:sparql [ sh:select \"SELECT $this { FILTER(!<urn:ex:x>()) }\" ] ."
            .to_owned(),
        "ex:x a sh:JSConstraint ; sh:jsFunctionName \"f\" .".to_owned(),
        "ex:x a sh:JSRule ; sh:jsFunctionName \"f\" .".to_owned(),
        "ex:x a sh:JSTarget ; sh:jsFunctionName \"f\" .".to_owned(),
        "ex:x a sh:JSTargetType ; sh:jsFunctionName \"f\" .".to_owned(),
        "ex:S sh:targetNode ex:a ; sh:js [] ; sh:deactivated true .".to_owned(),
        component(&format!("; sh:validator {SCRIPT}")),
        component(&format!("; sh:validator {SCRIPT}, {ASK}")) + APPLIED,
        component(&format!("; sh:validator {ASK}, {SCRIPT}")) + APPLIED,
        component(&format!("; sh:nodeValidator {SCRIPT}, {SELECT}")) + APPLIED,
        component(&format!("; sh:nodeValidator {SCRIPT} ; sh:validator {ASK}")) + APPLIED,
        component(&format!("; sh:validator {SCRIPT}")) + APPLIED + " ex:S sh:deactivated true .",
    ] {
        for advanced in [false, true] {
            let compiled = program(&body, advanced);
            assert!(!compiled.uses_extensions(), "{body} advanced={advanced}");
            compiled.validate(&mut data(), Options::default()).unwrap();
        }
    }
}

/// A rule or target in JavaScript runs in advanced mode only.
#[test]
fn a_rule_or_target_in_javascript_needs_a_host_in_advanced_mode() {
    for body in [
        "ex:S sh:targetNode ex:a ; sh:rule [ a sh:JSRule ] .",
        "ex:S a sh:NodeShape ; sh:rule [ a sh:JSRule ] .",
        "ex:S sh:targetNode ex:a ; sh:deactivated true ; sh:rule [ a sh:JSRule ] .",
        "ex:S a sh:NodeShape ; sh:target [ a sh:JSTarget ] .",
        "ex:T a sh:JSTargetType . ex:S a sh:NodeShape ; sh:target [ a ex:T ] .",
    ] {
        assert!(program(body, true).uses_extensions(), "{body}");
        assert!(!program(body, false).uses_extensions(), "{body}");
    }
}

/// A validator in JavaScript does not hide the ASK validator.
#[test]
fn the_ask_validator_is_used_beside_a_role_in_javascript() {
    let body = component(&format!("; sh:nodeValidator {SCRIPT} ; sh:validator {ASK}")) + APPLIED;
    for advanced in [false, true] {
        let compiled = program(&body, advanced);
        for host in [None, Some(None), Some(Some(false)), Some(Some(true))] {
            let extensions = host.map(|javascript| {
                Extensions(Arc::new(Host {
                    javascript,
                    ..Host::default()
                }))
            });
            let options = Options {
                extensions,
                ..Options::default()
            };
            let report = compiled.validate(&mut data(), options).unwrap();
            assert_eq!(report.text.matches("Constraint Violation in").count(), 1);
        }
    }
}

/// Where only the validator in JavaScript suits a shape, the host decides: it runs it, it runs
/// no JavaScript, so that the constraint is ignored, or it cannot tell, and nothing is lost.
#[test]
fn a_constraint_that_only_javascript_can_check_is_left_to_the_host() {
    for (validators, shape) in [
        (
            format!("; sh:nodeValidator {SCRIPT} ; sh:propertyValidator {SELECT}"),
            APPLIED,
        ),
        (
            format!("; sh:validator {SCRIPT} ; sh:propertyValidator {SELECT}"),
            APPLIED,
        ),
        (
            format!("; sh:propertyValidator {SCRIPT} ; sh:nodeValidator {SELECT}"),
            "ex:S sh:path ex:p ; sh:targetNode ex:a ; <http://example.org/c> 1 .",
        ),
    ] {
        let compiled = program(&(component(&validators) + shape), false);
        assert!(compiled.uses_extensions(), "{validators}");
        assert!(compiled.ignored_constraints().is_empty(), "{validators}");
        let run = |javascript| {
            let host = Extensions(Arc::new(Host {
                javascript,
                ..Host::default()
            }));
            compiled.validate(
                &mut data(),
                Options {
                    extensions: Some(host),
                    ..Options::default()
                },
            )
        };
        assert!(run(Some(true)).unwrap().conforms);
        assert!(run(Some(false)).unwrap().conforms);
        assert!(
            matches!(run(None), Err(Error::Unsupported(_))),
            "{validators}"
        );
        assert!(matches!(
            compiled.validate(&mut data(), Options::default()),
            Err(Error::Unsupported(_))
        ));
    }
    // No validator at all for the other kind of shape: nothing to run.
    let compiled = program(
        &(component(&format!("; sh:propertyValidator {SCRIPT}, {SELECT}")) + APPLIED),
        false,
    );
    assert!(!compiled.uses_extensions());
    assert_eq!(compiled.ignored_constraints().len(), 1);
}

/// The reference refuses such a declaration, also when no shape uses it.
#[test]
fn a_validator_in_no_language_beside_one_in_javascript_needs_the_host() {
    let body = component(&format!(
        "; sh:nodeValidator [ sh:message \"x\" ] ; sh:validator {SCRIPT}"
    ));
    assert!(program(&body, false).uses_extensions());
}

/// Every place from which a program can call a function in JavaScript.
#[test]
fn a_function_in_javascript_that_may_be_called_needs_a_host() {
    let query = "sh:prefixes ex:o ; sh:select \"SELECT $this { $this ?p ?o FILTER(ex:f(?o)) }\"";
    let ask = "[ a sh:SPARQLAskValidator ; sh:ask \"ASK { FILTER(<urn:ex:f>($value)) }\" ]";
    for body in [
        format!("ex:S sh:targetNode ex:a ; sh:sparql [ {query} ] ."),
        format!("ex:S a sh:NodeShape ; sh:sparql [ {query} ] ."),
        format!("ex:S sh:targetNode ex:a ; sh:deactivated true ; sh:sparql [ {query} ] ."),
        format!(
            "ex:S a sh:NodeShape ; sh:target [ a sh:SPARQLTarget ; {} ] .",
            query.replace("$this", "?this")
        ),
        "ex:S sh:targetNode ex:a ; sh:rule [ a sh:SPARQLRule ; sh:construct \
         \"CONSTRUCT { $this <urn:ex:q> 1 } WHERE { FILTER(<urn:ex:f>()) }\" ] ."
            .to_owned(),
        format!(
            "ex:N a sh:NodeShape ; sh:sparql [ {query} ] . ex:S sh:targetNode ex:a ; sh:rule \
                 [ a sh:TripleRule ; sh:condition ex:N ; sh:subject sh:this ; sh:predicate ex:q ; sh:object 1 ] ."
        ),
        "ex:S sh:targetNode ex:a ; sh:rule [ a sh:TripleRule ; sh:subject sh:this ; \
         sh:predicate ex:q ; sh:object [ ex:f ( sh:this ) ] ] ."
            .to_owned(),
        "ex:S sh:targetNode ex:a ; sh:expression [ ex:f ( sh:this ) ] .".to_owned(),
        format!(
            "ex:S sh:targetNode ex:a ; sh:expression [ sh:filterShape [ a sh:NodeShape ; \
                 sh:sparql [ {query} ] ] ; sh:nodes sh:this ] ."
        ),
        "ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:q ; sh:values [ ex:f ( sh:this ) ] ] ."
            .to_owned(),
        "ex:g a sh:SPARQLFunction ; sh:ask \"ASK { FILTER(<urn:ex:f>()) }\" . \
         ex:S sh:targetNode ex:a ; sh:sparql [ sh:select \
         \"SELECT $this { FILTER(<urn:ex:g>()) }\" ] ."
            .to_owned(),
        component(&format!("; sh:validator {ask}")) + APPLIED,
        "ex:S sh:targetNode ex:a ; sh:message \"{ex:f()}\" .".to_owned(),
    ] {
        let body = format!(
            "ex:o sh:declare [ sh:prefix \"ex\" ; sh:namespace \"urn:ex:\"^^xsd:anyURI ] . \
             ex:f a sh:JSFunction . {body}"
        );
        assert!(program(&body, true).uses_extensions(), "{body}");
    }
}

#[test]
fn extension_vocabulary_compiles_but_refuses_validation_without_a_host() {
    for (body, advanced) in [
        ("ex:f a sh:SHACLFunction .", true),
        (
            "ex:f a sh:JSFunction . ex:S sh:targetNode ex:a ; sh:sparql \
             [ sh:select \"SELECT $this { FILTER(<urn:ex:f>()) }\" ] .",
            true,
        ),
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

/// Whatever else the shapes contain: a host function that is not declared in JavaScript is one
/// for node expressions only, as in pySHACL.
#[test]
fn host_functions_for_expressions_are_unknown_in_sparql() {
    let query = "ex:S sh:targetNode ex:a ; sh:sparql [ sh:select \
                 'SELECT $this { FILTER(<urn:ex:f>($this)) }' ] .";
    let expression = "ex:E sh:targetNode ex:a ; sh:expression [ ex:f ( sh:this ) ] .";
    for (shapes, calls) in [(query.to_owned(), 0), (format!("{query} {expression}"), 1)] {
        let host = Arc::new(Host {
            function_result: Some(Literal::from(true).into()),
            ..Host::default()
        });
        let report = program(&shapes, true)
            .validate(&mut data(), options(&host))
            .unwrap();
        assert!(report.conforms, "{shapes}");
        let called = host
            .calls()
            .iter()
            .filter(|call| call.starts_with("call "))
            .count();
        assert_eq!(called, calls, "{shapes}");
    }
}

/// A query that selects the focus nodes can call the same functions as a constraint.
#[test]
fn host_functions_are_called_from_target_queries() {
    let query = "sh:select \"SELECT ?this { ?this ?p ?o FILTER(<urn:ex:f>(?this, ?o)) }\"";
    for target in [
        format!("ex:S a sh:NodeShape ; sh:target [ a sh:SPARQLTarget ; {query} ] ; "),
        format!(
            "ex:T a sh:SPARQLTargetType ; <http://www.w3.org/2000/01/rdf-schema#subClassOf> sh:Target ; {query} . \
             ex:D a ex:T . ex:S a sh:NodeShape ; sh:target ex:D ; "
        ),
    ] {
        let compiled = program(
            &format!("ex:f a sh:JSFunction . {target} sh:nodeKind sh:Literal ."),
            true,
        );
        for selected in [true, false] {
            let host = Arc::new(Host {
                function_result: Some(Literal::from(selected).into()),
                ..Host::default()
            });
            let report = compiled.validate(&mut data(), options(&host)).unwrap();
            assert_eq!(report.conforms, !selected, "{target} {selected}");
        }
        let host = Arc::new(Host {
            fail: true,
            ..Host::default()
        });
        assert!(compiled.validate(&mut data(), options(&host)).is_err());
    }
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
fn a_host_rule_can_say_something_about_a_literal_but_not_about_a_triple_term() {
    let compiled = program(
        "ex:S sh:targetNode ex:a ; sh:rule [ a sh:JSRule ] .
         ex:T a sh:NodeShape ; sh:targetSubjectsOf ex:derived ; sh:nodeKind sh:IRI .",
        true,
    );
    let answer = |subject: Term| {
        let host = Arc::new(Host {
            rule_subject: Some(subject),
            ..Host::default()
        });
        compiled.validate(&mut data(), options(&host))
    };
    let report = answer(Literal::from("x").into()).unwrap();
    assert!(!report.conforms);
    let [left_out] = report.left_out.as_slice() else {
        panic!("one rule left something out: {:?}", report.left_out);
    };
    assert_eq!(left_out.count, 1);
    assert!(left_out.to_string().contains("1 fact about a literal"));

    let term = Triple::new(
        NamedNode::new_unchecked("urn:ex:a"),
        NamedNode::new_unchecked("urn:ex:p"),
        Literal::from("x"),
    );
    let error = answer(term.into()).err().unwrap().to_string();
    assert!(error.contains("is not a resource"), "{error}");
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

fn statement(predicate: &str) -> Triple {
    Triple::new(
        NamedNode::new_unchecked("urn:ex:a"),
        NamedNode::new_unchecked(format!("urn:ex:{predicate}")),
        NamedNode::new_unchecked("urn:ex:b"),
    )
}

fn changes(added: &[&str], removed: &[&str]) -> HostChanges {
    let all = |names: &[&str]| names.iter().map(|name| statement(name)).collect();
    HostChanges {
        added: all(added),
        removed: all(removed),
    }
}

const CALLER: &str = "ex:S a sh:NodeShape ; sh:targetNode ex:a ; sh:order 1 ; sh:rule [
    a sh:TripleRule ; sh:subject sh:this ; sh:predicate ex:called ; sh:object [ ex:f ( sh:this ) ] ] .";
const READER: &str = "ex:R a sh:NodeShape ; sh:targetSubjectsOf ex:q ; sh:order 2 ; sh:rule [
    a sh:TripleRule ; sh:subject sh:this ; sh:predicate ex:read ; sh:object [ sh:path ex:q ] ] .";

/// The predicates that the rules added, and whether the data conforms afterwards.
fn run_rules(
    shapes: &str,
    iterate_rules: bool,
    script: impl Fn() -> Vec<HostChanges>,
) -> (Vec<String>, bool) {
    let compiled = program(shapes, true);
    let given = || {
        let host = Arc::new(Host {
            function_result: Some(Literal::from(true).into()),
            changes: Mutex::new(script().into()),
            ..Host::default()
        });
        Options {
            iterate_rules,
            ..options(&host)
        }
    };
    let delta = compiled.expand_rules_delta(&mut data(), given()).unwrap();
    let mut added: Vec<_> = delta
        .graph
        .iter()
        .map(|quad| quad.predicate.as_str().replace("urn:ex:", ""))
        .collect();
    added.sort();
    let staged = compiled.validate_delta(&data(), given()).unwrap();
    assert_eq!(staged.additions.len(), delta.graph.len());
    let store = oxigraph::store::Store::new().unwrap();
    store
        .extend(data().iter().map(QuadRef::into_owned))
        .unwrap();
    let stored = compiled.validate_store(&store, given(), true).unwrap();
    assert_eq!(store.len().unwrap(), 2 + delta.graph.len());
    let report = compiled.validate(&mut data(), given()).unwrap();
    assert_eq!(report.conforms, staged.report.conforms);
    assert_eq!(report.conforms, stored.conforms);
    (added, report.conforms)
}

#[test]
fn what_runs_after_a_rule_sees_what_a_host_function_added() {
    let adds = || vec![changes(&["q", "q"], &[])];
    let shapes = format!(
        "{CALLER} ex:T a sh:NodeShape ; sh:targetNode ex:a ; sh:property [ sh:path ex:q ; sh:maxCount 0 ] ."
    );
    let (added, conforms) = run_rules(&shapes, false, adds);
    assert_eq!(added, ["called", "q"]);
    assert!(!conforms);
    // The target and the path of a later rule.
    let (added, conforms) = run_rules(&format!("{CALLER} {READER}"), false, adds);
    assert_eq!(added, ["called", "q", "read"]);
    assert!(conforms);
}

#[test]
fn what_a_host_function_added_can_go_again() {
    // `p` was in the data before, so no callback can have added it.
    let script = || {
        vec![
            changes(&["q", "p"], &[]),
            changes(&[], &["q", "p", "called"]),
        ]
    };
    let second = CALLER
        .replace("ex:S", "ex:S2")
        .replace("sh:order 1", "sh:order 2")
        .replace("ex:called", "ex:called2");
    let reader = READER.replace("sh:order 2", "sh:order 3");
    let (added, _) = run_rules(&format!("{CALLER} {second} {reader}"), false, script);
    assert_eq!(added, ["called", "called2"]);
}

#[test]
fn repeated_rules_see_what_a_host_function_added_and_still_end() {
    let shapes = CALLER.replacen(
        "sh:rule [",
        "sh:rule [ a sh:TripleRule ; sh:order 0 ; sh:subject sh:this ; sh:predicate ex:read ;
           sh:object [ sh:path ex:q ] ] , [ sh:order 1 ;",
        1,
    );
    // The same statement after each rule of each pass.
    let script = || (0..50).map(|_| changes(&["q"], &[])).collect();
    let (added, _) = run_rules(&shapes, true, script);
    assert_eq!(added, ["called", "q", "read"]);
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
