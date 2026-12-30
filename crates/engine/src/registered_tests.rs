//! Functions of the host program in the SPARQL of shapes.
use std::sync::{Arc, Mutex};

use oxigraph::model::{Literal, NamedNode, Term};
use turbo_rdf_io::RdfSyntax;

use crate::{
    CompiledShapes, Error, FunctionHost, IndexedShapesSource, Options, RegisteredFunctions, Result,
    parse_dataset,
};

const PREFIXES: &str = "@prefix : <urn:t/> . @prefix sh: <http://www.w3.org/ns/shacl#> . \
    @prefix xsd: <http://www.w3.org/2001/XMLSchema#> . ";
const CONSTRAINT: &str = "sh:sparql [ sh:select 'SELECT $this { FILTER(<urn:t/f>($this)) }' ]";

struct Host {
    answer: fn() -> Result<Option<Term>>,
    // bounded: the calls of one small test.
    calls: Mutex<Vec<(String, Vec<Term>)>>,
}

impl FunctionHost for Host {
    fn call(&self, name: &NamedNode, arguments: &[Term]) -> Result<Option<Term>> {
        let call = (name.as_str().to_owned(), arguments.to_vec());
        self.calls.lock().unwrap().push(call);
        (self.answer)()
    }
}

fn compiled(shapes: &str) -> CompiledShapes {
    let text = format!("{PREFIXES}{shapes}");
    let source = IndexedShapesSource::parse_graph(&text, RdfSyntax::Turtle, None).unwrap();
    CompiledShapes::compile(source, true).unwrap()
}

/// Whether `:a` conforms, and the number of calls.
fn outcome(shapes: &str, answer: fn() -> Result<Option<Term>>) -> (Result<bool>, usize) {
    let shapes = compiled(shapes);
    let host = Arc::new(Host {
        answer,
        calls: Mutex::default(),
    });
    // A host may name more functions than the shapes call, and also one that they declare.
    let names = shapes.called_functions().iter().cloned();
    let names = names.chain([NamedNode::new_unchecked("urn:t/f")]);
    let options = Options {
        registered: Some(RegisteredFunctions::new(names, host.clone())),
        ..Options::default()
    };
    let data = parse_dataset(&format!("{PREFIXES}:a a :C ."), RdfSyntax::Turtle, None).unwrap();
    let conforms = shapes
        .validate_staged(&data, options)
        .map(|report| report.conforms);
    let calls = host.calls.lock().unwrap().len();
    (conforms, calls)
}

fn yes() -> Result<Option<Term>> {
    Ok(Some(Literal::from(true).into()))
}

#[test]
fn a_program_lists_the_functions_that_its_queries_call_and_does_not_declare() {
    let shapes = compiled(
        ":declared a sh:SPARQLFunction ; sh:parameter [ sh:path :x ] ; sh:returnType xsd:boolean ;
             sh:ask 'ASK { FILTER(<urn:t/in-function>($x)) }' .
         :T a sh:SPARQLTargetType ; sh:parameter [ sh:path :k ] ;
             sh:select 'SELECT ?this { ?this a $k FILTER(<urn:t/in-type>(?this) && REGEX(STR(?this), \"a\")) }' .
         :K a sh:ConstraintComponent ; sh:parameter [ sh:path :q ] ;
             sh:validator [ a sh:SPARQLAskValidator ; sh:ask 'ASK { FILTER(<urn:t/in-ask>($value)) }' ] .
         :S a sh:NodeShape ; :q 1 ;
             sh:target [ a :T ; :k :C ] , [ a sh:SPARQLTarget ;
                 sh:select 'SELECT ?this { ?this ?p ?o FILTER EXISTS { FILTER(<urn:t/in-target>(?o)) } }' ] ;
             sh:sparql [ sh:select 'SELECT $this { FILTER(<urn:t/declared>($this) || <urn:t/twice>(<urn:t/twice>(1))) }' ] ;
             sh:rule [ a sh:SPARQLRule ;
                 sh:construct 'CONSTRUCT { $this <urn:t/p> ?v } { BIND(<urn:t/in-rule>($this) AS ?v) }' ] .",
    );
    let names: Vec<_> = shapes
        .called_functions()
        .iter()
        .map(NamedNode::as_str)
        .collect();
    let expected =
        ["ask", "function", "rule", "target", "type"].map(|name| format!("urn:t/in-{name}"));
    assert_eq!(names[..5], expected);
    assert_eq!(names[5..], ["urn:t/twice"]);
}

#[test]
fn a_registered_function_is_no_extension() {
    let shapes = compiled(&format!(":S sh:targetClass :C ; {CONSTRAINT} ."));
    assert!(!shapes.uses_extensions());
}

#[test]
fn a_call_decides_a_constraint() {
    let shapes = format!(":S sh:targetClass :C ; {CONSTRAINT} .");
    let (conforms, calls) = outcome(&shapes, yes);
    assert!(!conforms.unwrap());
    assert_eq!(calls, 1);
    let (conforms, calls) = outcome(&shapes, || Ok(None));
    assert!(conforms.unwrap());
    assert_eq!(calls, 1);
}

#[test]
fn an_error_of_the_host_stops_the_evaluation() {
    let shapes =
        format!(":S sh:targetClass :C ; {CONSTRAINT} . :Z sh:targetClass :C ; {CONSTRAINT} .");
    let (conforms, calls) = outcome(&shapes, || Err(Error::Extension));
    assert!(conforms.is_err());
    assert_eq!(calls, 1);
}

#[test]
fn a_function_of_the_shapes_graph_comes_first() {
    let shapes = format!(
        ":f a sh:SPARQLFunction ; sh:parameter [ sh:path :x ] ; sh:returnType xsd:boolean ;
             sh:ask 'ASK {{ FILTER(false) }}' . :S sh:targetClass :C ; {CONSTRAINT} ."
    );
    let (conforms, calls) = outcome(&shapes, yes);
    assert!(conforms.unwrap());
    assert_eq!(calls, 0);
}
