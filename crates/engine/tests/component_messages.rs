//! Result messages of SPARQL constraints and constraint components.
//!
//! Without a message of the component or the query, they are as pySHACL 0.40.2 with RDFLib 7.6.0
//! writes them. pySHACL loses those two; they follow the order of SHACL 1.0, section 5.3.2: the
//! variable `message`, then the constraint or validator, then the component.
use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::oxigraph::model::Term;
use pyshacl_turbo_engine::{CompiledShapes, Error, IndexedShapesSource, Options, parse_dataset};

/// Result messages of the one result for `ex:a`, whose `ex:v` is `"x"`.
fn messages(shape: &str, validator: &str) -> Vec<String> {
    let shapes = format!(
        "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
         ex:S sh:targetNode ex:a ; ex:min 1 ; {shape} .
         ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:min ] ; {validator} ."
    );
    let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    let mut data = parse_dataset(
        "<http://example.org/a> <http://example.org/v> 'x' .",
        RdfSyntax::Turtle,
        None,
    )
    .unwrap();
    let report = CompiledShapes::compile(shapes, false)
        .unwrap()
        .validate(&mut data, Options::default())
        .unwrap();
    let mut found: Vec<_> = report
        .graph
        .iter()
        .filter(|quad| quad.predicate.as_str().ends_with("#resultMessage"))
        .map(|quad| Term::from(quad.object).to_string())
        .collect();
    found.sort();
    found
}

const ASK: &str =
    "sh:validator [ a sh:SPARQLAskValidator ; sh:ask 'ASK { FILTER ($value = $min) }' ;";
const SELECT: &str = "sh:nodeValidator [ a sh:SPARQLSelectValidator ;
    sh:select 'SELECT $this WHERE { $this <http://example.org/v> ?any }' ;";

#[test]
fn the_shape_message_is_copied_without_filling_in_variables() {
    let shape = "sh:path ex:v ; sh:message 'shape {$value}'@en";
    assert_eq!(
        messages(shape, &format!("{ASK} sh:message 'component {{$value}}' ]")),
        [r#""component x""#, r#""shape {$value}"@en"#]
    );
    assert_eq!(
        messages(shape, &format!("{ASK} ]")),
        [r#""shape {$value}"@en"#]
    );
}

#[test]
fn a_component_message_keeps_its_language() {
    assert_eq!(
        messages(
            "sh:path ex:v",
            &format!("{ASK} sh:message '{{?value}} is not {{$min}}'@en, '{{$min}}'@nl ]")
        ),
        [r#""1"@nl"#, r#""x is not 1"@en"#]
    );
}

#[test]
fn a_property_shape_message_names_the_path() {
    assert_eq!(
        messages(
            "sh:path ex:v",
            &format!("{ASK} sh:message '{{$path}} {{?path}}' ]")
        ),
        [r#""http://example.org/v http://example.org/v""#]
    );
}

#[test]
fn a_node_shape_message_names_the_focus_node_as_the_value() {
    assert_eq!(
        messages(
            "a sh:NodeShape",
            &format!("{SELECT} sh:message '{{?value}} {{$path}}' ]")
        ),
        [r#""http://example.org/a {$path}""#]
    );
}

#[test]
fn a_component_gives_its_message_when_the_validator_has_none() {
    let component = "sh:message 'component {$value} is not {?min}'@en, 'onderdeel {$min}'@nl";
    assert_eq!(
        messages("sh:path ex:v", &format!("{component} ; {ASK} ]")),
        [r#""component x is not 1"@en"#, r#""onderdeel 1"@nl"#]
    );
    assert_eq!(
        messages(
            "a sh:NodeShape",
            &format!("sh:message 'component {{$this}}' ; {SELECT} ]")
        ),
        [r#""component http://example.org/a""#]
    );
}

#[test]
fn a_validator_message_replaces_the_one_of_the_component() {
    assert_eq!(
        messages(
            "sh:path ex:v",
            &format!("sh:message 'component', 'onderdeel'@nl ; {ASK} sh:message 'validator' ]")
        ),
        [r#""validator""#]
    );
}

#[test]
fn a_component_message_joins_the_shape_message_like_a_validator_message() {
    assert_eq!(
        messages(
            "sh:path ex:v ; sh:message 'shape {$value}'",
            &format!("sh:message 'component {{$value}}' ; {ASK} ]")
        ),
        [r#""component x""#, r#""shape {$value}""#]
    );
}

/// The messages of an `sh:sparql` constraint whose query is `select`.
fn constraint_messages(select: &str, message: &str) -> Vec<String> {
    messages(
        &format!("a sh:NodeShape ; sh:sparql [ sh:select '{select}' ; {message} ]"),
        "sh:validator [ a sh:SPARQLAskValidator ; sh:ask 'ASK {}' ]",
    )
}

#[test]
fn a_message_of_the_query_replaces_the_declared_one() {
    let query = "SELECT $this (\"van {?value} {$this}\"@nl AS ?message) ?value \
        WHERE { $this <http://example.org/v> ?value }";
    for declared in ["", "sh:message 'declared'"] {
        assert_eq!(
            constraint_messages(query, declared),
            [r#""van x http://example.org/a"@nl"#]
        );
    }
    let validator = r#"sh:message 'component' ; sh:nodeValidator [ a sh:SPARQLSelectValidator ;
        sh:message 'validator' ;
        sh:select 'SELECT $this ("query {$min}" AS ?message) WHERE { }' ]"#;
    assert_eq!(messages("a sh:NodeShape", validator), [r#""query 1""#]);
}

#[test]
fn a_query_without_a_usable_message_keeps_the_declared_one() {
    for unusable in ["?absent", "?message", "<http://example.org/iri>", "7"] {
        let query = if unusable == "?message" {
            "SELECT $this ?message WHERE { }".to_owned()
        } else {
            format!("SELECT $this ({unusable} AS ?message) WHERE {{ }}")
        };
        assert_eq!(
            constraint_messages(&query, "sh:message 'declared'"),
            [r#""declared""#],
            "{unusable}"
        );
    }
}

#[test]
fn a_parameter_with_the_name_message_is_no_message_of_the_query() {
    let validator = "sh:parameter [ sh:path ex:message ] ;
        sh:validator [ a sh:SPARQLAskValidator ; sh:ask 'ASK { FILTER ($value = $min) }' ;
            sh:message 'declared {$message}' ]";
    assert_eq!(
        messages("sh:path ex:v ; ex:message 'parameter'", validator),
        [r#""declared parameter""#]
    );
}

#[test]
fn a_query_that_cannot_be_parsed_is_a_failure() {
    // SHACL 1.0, section 5.2.1: "MUST produce a failure if the resulting query string cannot be
    // parsed into a valid SPARQL 1.1 query", which includes an unknown prefix.
    for shape in [
        "ex:S sh:targetNode ex:a ; sh:sparql [ sh:select 'SELECT $this WHERE { $this ?p' ] .",
        "ex:S sh:targetNode ex:a ; sh:sparql [ sh:select 'SELECT $this { $this no:p 1 }' ] .",
        "ex:S sh:targetNode ex:a ; ex:min 1 .
         ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:min ] ;
            sh:validator [ a sh:SPARQLAskValidator ; sh:ask 'ASK { FILTER ($value = ) }' ] .",
    ] {
        let shapes = format!(
            "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> . {shape}"
        );
        let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
        let error = CompiledShapes::compile(shapes, false).err().unwrap();
        assert!(
            matches!(&error, Error::ValidationFailure(text) if text.contains("SPARQL parse error")),
            "{shape}: {error}"
        );
    }
}

/// SHACL 1.0, section 6.2.3: without a suitable validator, the constraint is ignored.
#[test]
fn a_component_without_a_suitable_validator_is_ignored() {
    let property_only = SELECT.replace("sh:nodeValidator", "sh:propertyValidator");
    assert!(messages("a sh:NodeShape", &format!("{property_only} ]")).is_empty());
    let node_only = format!("{SELECT} ]");
    assert!(messages("sh:path ex:v", &node_only).is_empty());
    assert_eq!(messages("a sh:NodeShape", &node_only).len(), 1);
}

/// The report cannot show an ignored constraint, so the compiled shapes name it, once.
#[test]
fn an_ignored_constraint_is_named_once_for_each_shape_and_component() {
    let ignored = |shape: &str| {
        let shapes = format!(
            "@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
             ex:S sh:targetNode ex:a ; {shape} .
             ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:min ] ; {SELECT} ] ."
        );
        let shapes = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
        CompiledShapes::compile(shapes, false)
            .unwrap()
            .ignored_constraints()
            .iter()
            .map(|ignored| (ignored.shape.to_string(), ignored.component.to_string()))
            .collect::<Vec<_>>()
    };
    let expected = (
        "<http://example.org/S>".to_owned(),
        "<http://example.org/C>".to_owned(),
    );
    assert_eq!(ignored("sh:path ex:v ; ex:min 1, 2"), [expected]);
    assert!(ignored("a sh:NodeShape ; ex:min 1").is_empty());
    assert!(ignored("sh:path ex:v ; ex:min 1 ; sh:deactivated true").is_empty());
}

/// SHACL 1.0 has no syntax rule for the messages of a component, so another value than a
/// literal does not stop the validation.
#[test]
fn a_component_message_that_is_no_literal_is_skipped() {
    let generic = messages("sh:path ex:v", &format!("{ASK} ]"));
    assert_eq!(generic.len(), 1);
    let component = |message| messages("sh:path ex:v", &format!("{ASK} ] ; sh:message {message}"));
    assert_eq!(component("ex:notliteral"), generic);
    assert_eq!(component("ex:notliteral, 'text'"), ["\"text\""]);
}

/// SHACL 1.0, section 6.2.3: a processor uses one of several validators. DASH declares one in
/// JavaScript beside the one in SPARQL, so the one that needs no other host is used.
#[test]
fn one_of_several_validators_is_used() {
    let script = "[ sh:jsFunctionName 'f' ]";
    let typed = "[ a sh:JSValidator ; sh:jsFunctionName 'f' ]";
    for (shape, role, query) in [
        (
            "a sh:NodeShape",
            "validator",
            "sh:ask 'ASK { FILTER ($value = $min) }'",
        ),
        (
            "a sh:NodeShape",
            "nodeValidator",
            "sh:select 'SELECT $this WHERE { $this ?p ?o }'",
        ),
        (
            "sh:path ex:v",
            "propertyValidator",
            "sh:select 'SELECT $this WHERE { $this ?p ?o }'",
        ),
    ] {
        for validators in [
            format!("[ {query} ; sh:message 'used' ], {script}"),
            format!("{script}, [ {query} ; sh:message 'used' ]"),
            format!("{typed}, [ {query} ; sh:message 'used' ]"),
            format!("[ {query} ; sh:message 'used' ], [ {query} ; sh:message 'used' ]"),
        ] {
            let found = messages(shape, &format!("sh:{role} {validators}"));
            assert_eq!(found, ["\"used\""], "{shape} {validators}");
        }
    }
}

/// Which one is used does not depend on the names of blank nodes or the order in the file.
#[test]
fn the_choice_between_validators_is_always_the_same() {
    let validators = |order: [&str; 3]| {
        let each = order.map(|text| {
            format!("[ sh:ask 'ASK {{ FILTER ($value = \"{text}\") }}' ; sh:message '{text}' ]")
        });
        messages(
            "a sh:NodeShape",
            &format!("sh:validator {}", each.join(", ")),
        )
    };
    assert_eq!(validators(["b", "c", "a"]), ["\"a\""]);
    assert_eq!(validators(["c", "a", "b"]), ["\"a\""]);
}
