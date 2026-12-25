//! `use_shapes` as pySHACL 0.40.2 defines it (`_build_node_shape_cache_from_list`
//! and `is_filtered_out_shape`): a selected shape brings its blank-node shapes,
//! and references to named shapes outside the selection are skipped. Every
//! expected result below was observed with pySHACL 0.40.2 and RDFLib 7.6.0.
use oxigraph::model::{NamedNode, Term};
use pyshacl_turbo_engine::RdfSyntax;
use pyshacl_turbo_engine::{
    CompileOptions, CompiledShapes, Error, IndexedShapesSource, Options, Result, ValidationReport,
    oxigraph, parse_dataset,
};

const PREFIXES: &str = "@prefix : <urn:t:> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n";
const DATA: &str = ":a a :P ; :v 'x' ; :w 'y' ; :n 0, 2, 5, 's' .";
/// `:Q` is violated by `:a`; `:N` contains it; `:a` is no `:Literal`.
const NAMED: &str = ":Q a sh:PropertyShape ; sh:path :v ; sh:datatype xsd:integer .
:N a sh:NodeShape ; sh:property [ sh:path :v ; sh:datatype xsd:integer ] .
:Literal a sh:NodeShape ; sh:nodeKind sh:Literal . :Iri a sh:NodeShape ; sh:nodeKind sh:IRI .
:Integer sh:datatype xsd:integer .\n";

fn selection(names: &[&str]) -> Vec<Term> {
    names
        .iter()
        .map(|name| NamedNode::new(format!("urn:t:{name}")).unwrap().into())
        .collect()
}

fn compile(shapes: &str, use_shapes: &[&str], conditional_shapes: bool) -> Result<CompiledShapes> {
    CompiledShapes::compile_options(
        IndexedShapesSource::parse_graph(&format!("{PREFIXES}{shapes}"), RdfSyntax::Turtle, None)
            .unwrap(),
        CompileOptions {
            conditional_shapes,
            use_shapes: selection(use_shapes),
            ..CompileOptions::default()
        },
    )
}

fn validate(program: &CompiledShapes, options: Options) -> ValidationReport {
    let data = format!("{PREFIXES}{DATA}");
    let mut data = parse_dataset(&data, RdfSyntax::Turtle, None).unwrap();
    program.validate(&mut data, options).unwrap()
}

/// Top-level results by constraint component, without the common suffix.
fn components(report: &ValidationReport) -> Vec<String> {
    let mut found: Vec<_> = report
        .text
        .lines()
        .filter(|line| line.starts_with("Constraint Violation in "))
        .map(|line| {
            let name = line.split(' ').nth(3).unwrap();
            name.trim_end_matches("ConstraintComponent").to_owned()
        })
        .collect();
    found.sort();
    found
}

fn check(body: &str, use_shapes: &[&str], expected: &[&str]) {
    let shapes = format!(":S a sh:NodeShape ; sh:targetClass :P ; {body} .\n{NAMED}");
    let program = compile(&shapes, use_shapes, false).unwrap();
    let report = validate(
        &program,
        Options {
            use_shapes: selection(use_shapes),
            ..Options::default()
        },
    );
    assert_eq!(components(&report), expected, "{use_shapes:?}: {body}");
    assert_eq!(report.conforms, expected.is_empty());
}

#[test]
fn references_to_unselected_named_shapes_are_skipped() {
    for (body, expected) in [
        ("sh:property :Q", &[][..]),
        (
            "sh:property :Q, [ sh:path :w ; sh:maxCount 0 ]",
            &["MaxCount"],
        ),
        (
            "sh:property [ sh:path :v ; sh:node :Literal ; sh:property :Q ]",
            &[],
        ),
        ("sh:node :N", &[]),
        ("sh:node [ sh:property :Q ]", &[]),
        ("sh:node :N, [ sh:nodeKind sh:Literal ]", &["Node"]),
        ("sh:not :Iri", &[]),
        ("sh:not [ sh:property :Q ]", &["Not"]),
        ("sh:and ( :N :Literal )", &[]),
        ("sh:and ( :Literal [ sh:nodeKind sh:IRI ] )", &[]),
        ("sh:or ( :N :Literal )", &[]),
        ("sh:or ( :Iri [ sh:nodeKind sh:Literal ] )", &["Or"]),
        ("sh:xone ( :N :Literal )", &[]),
        ("sh:xone ( :Iri [ sh:nodeKind sh:Literal ] )", &["Xone"]),
        (
            "sh:property [ sh:path :n ; sh:qualifiedValueShape :Integer ; sh:qualifiedMinCount 9 ]",
            &[],
        ),
        ("sh:property :Undefined", &[]),
        ("sh:node :Undefined", &[]),
    ] {
        check(body, &["S"], expected);
    }
}

#[test]
fn selected_and_blank_node_shapes_are_evaluated() {
    for (body, use_shapes, expected) in [
        ("sh:property :Q", &["S", "Q"][..], &["Datatype"][..]),
        (
            "sh:property [ sh:path :v ; sh:datatype xsd:integer ]",
            &["S"],
            &["Datatype"],
        ),
        ("sh:node :N, :Literal", &["S", "Literal"], &["Node"]),
        ("sh:not [ sh:nodeKind sh:IRI ]", &["S"], &["Not"]),
        ("sh:or ( :Iri :Literal )", &["S", "Literal"], &["Or"]),
        ("sh:or ( :Iri :Literal )", &["S", "Iri", "Literal"], &[]),
        (
            "sh:property [ sh:path :n ; sh:qualifiedValueShape [ sh:datatype xsd:integer ] ; sh:qualifiedMaxCount 0 ]",
            &["S"],
            &["QualifiedValueShape"],
        ),
    ] {
        check(body, use_shapes, expected);
    }
}

#[test]
fn closed_and_disjoint_siblings_follow_the_selection() {
    let closed =
        "sh:closed true ; sh:ignoredProperties ( rdf:type :n ) ; sh:property :Q, [ sh:path :w ]";
    check(closed, &["S"], &["Closed"]);
    check(closed, &["S", "Q"], &["Datatype"]);
    // Two integers besides 0 stay countable only while :Integer is no sibling.
    let siblings = "sh:property :X, [ sh:path :n ; sh:qualifiedValueShape :Integer ; sh:qualifiedMinCount 1 ] .
:X sh:path :n ; sh:qualifiedValueShape [ sh:nodeKind sh:Literal ] ;
    sh:qualifiedValueShapesDisjoint true ; sh:qualifiedMinCount 4";
    check(siblings, &["S", "X"], &[]);
    check(siblings, &["S", "X", "Integer"], &["QualifiedValueShape"]);
}

#[test]
fn unselected_shapes_are_not_read() {
    let broken = "sh:nodeKind sh:Literal . :Broken a sh:PropertyShape ; sh:datatype xsd:integer .
:Miscounted a sh:NodeShape ; sh:minCount 'x'";
    check(broken, &["S"], &["NodeKind"]);
    check(
        &format!("sh:property :Broken ; {broken}"),
        &["S"],
        &["NodeKind"],
    );
    assert!(compile(&format!(":S {broken} ."), &[], false).is_err());
    assert!(compile(&format!(":S {broken} ."), &["Broken"], false).is_err());
}

#[test]
fn an_undefined_selected_shape_is_a_load_error() {
    let Err(Error::ShapeLoad { message, .. }) = compile(NAMED, &["Undefined"], false) else {
        panic!("an undefined selected shape compiled");
    };
    assert_eq!(
        message,
        "Shape listed in use_shapes does not exist in the SHACL ShapesGraph."
    );
}

#[test]
fn selected_shapes_run_in_the_callers_order() {
    let shapes =
        ":A sh:targetClass :P ; sh:nodeKind sh:Literal . :B sh:targetClass :P ; sh:class :Z .";
    for (order, first) in [(["A", "B"], "NodeKind"), (["B", "A"], "Class")] {
        let report = validate(
            &compile(shapes, &order, false).unwrap(),
            Options {
                abort_on_first: true,
                use_shapes: selection(&order),
                ..Options::default()
            },
        );
        assert_eq!(components(&report), [first]);
    }
}

#[test]
fn member_shapes_and_conditional_shapes_follow_the_selection() {
    let program = compile(
        ":S sh:targetNode ( 1 ) ; sh:memberShape :Iri . :Iri sh:nodeKind sh:IRI .",
        &["S"],
        false,
    )
    .unwrap();
    assert_eq!(program.shape_nodes().count(), 1);
    // A condition decides whether its shape applies, so it is always evaluated.
    let program = compile(
        ":S sh:targetClass :P ; sh:nodeKind sh:Literal ; sh:condition :C .
:C sh:not [ sh:nodeKind sh:IRI ] .",
        &["S"],
        true,
    )
    .unwrap();
    assert_eq!(program.shape_nodes().count(), 3);
    let options = Options {
        use_shapes: selection(&["S"]),
        ..Options::default()
    };
    assert!(validate(&program, options).conforms);
}
