//! Result messages of SPARQL constraint components, as pySHACL 0.40.2 with
//! RDFLib 7.6.0 writes them for the same shapes and data.
use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::oxigraph::model::Term;
use pyshacl_turbo_engine::{CompiledShapes, IndexedShapesSource, Options, parse_dataset};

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
