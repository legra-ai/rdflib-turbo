//! Which kind of declaration an error is about.
use pyshacl_turbo_engine::{
    CompiledShapes, DeclarationKind, Error, IndexedShapesSource, RdfSyntax,
};

fn kind(declaration: &str) -> DeclarationKind {
    let shapes = format!(
        "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://e/> .
         ex:NoSelect a sh:SPARQLTargetType .
         ex:S a sh:NodeShape ; {declaration} ."
    );
    let source = IndexedShapesSource::parse_graph(&shapes, RdfSyntax::Turtle, None).unwrap();
    match CompiledShapes::compile(source, true) {
        Err(Error::Malformed { kind, message }) => {
            assert!(!message.is_empty());
            kind
        }
        Err(error) => panic!("{declaration}: {error:?}"),
        Ok(_) => panic!("{declaration} is accepted"),
    }
}

#[test]
fn an_error_names_the_kind_of_declaration() {
    use DeclarationKind::*;
    for (expected, declaration) in [
        (Shape, "sh:and 1"),
        (Shape, "sh:xone ex:notalist"),
        (Shape, "sh:deactivated 1"),
        (Shape, "sh:targetClass 1"),
        (Shape, "sh:property [ sh:path [ ex:q ex:v ] ]"),
        (Constraint, "sh:datatype ex:A, ex:B"),
        (Constraint, "sh:in (1), (2)"),
        (Constraint, "sh:sparql [ sh:select 1 ]"),
        (Constraint, "sh:closed 1"),
        (Constraint, "sh:target [ a ex:NoSelect ]"),
        (Rule, "sh:rule [ a sh:SPARQLRule ]"),
        (RuleType, "sh:rule 1"),
        (General, "sh:property 1"),
        (General, "sh:languageIn ( 1 )"),
        (General, "sh:property [ sh:path ( ex:p ) ]"),
    ] {
        assert_eq!(kind(declaration), expected, "{declaration}");
    }
}

#[test]
fn a_list_that_refers_to_itself_has_no_kind() {
    let shapes = "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
         @prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://e/> .
         ex:S a sh:NodeShape ; sh:in ex:L . ex:L rdf:first 1 ; rdf:rest ex:L .";
    let source = IndexedShapesSource::parse_graph(shapes, RdfSyntax::Turtle, None).unwrap();
    assert!(matches!(
        CompiledShapes::compile(source, true),
        Err(Error::RecursiveList)
    ));
}
