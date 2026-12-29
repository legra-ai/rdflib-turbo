//! A condition or filter that is no shape stops the rule or constraint that uses it.
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{CompiledShapes, Error, IndexedShapesSource, Options, RdfSyntax};

const MESSAGE: &str = "A SHACL Rule Condition must be an existing well-formed SHACL Shape.";
const TRIPLE: &str = "a sh:TripleRule; sh:subject sh:this; sh:predicate :p; sh:object :o";
const SPARQL: &str =
    "a sh:SPARQLRule; sh:construct 'CONSTRUCT { $this <urn:p> <urn:o> } WHERE { }'";

/// The number of facts that the rule adds about `:a` and `:b`.
fn apply(rule: &str, condition: &str, more: &str, options: Options) -> Result<usize, Error> {
    expand(&format!("{rule}; sh:condition {condition}"), more, options)
}

fn expand(rule: &str, more: &str, options: Options) -> Result<usize, Error> {
    let source = IndexedShapesSource::parse_graph(
        &format!(
            "@prefix : <urn:>. @prefix sh: <http://www.w3.org/ns/shacl#>. \
             @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#>. \
             :S a sh:NodeShape; sh:targetNode :a, :b; sh:rule [{rule}]. {more}"
        ),
        RdfSyntax::Turtle,
        None,
    )?;
    let mut data = Dataset::new();
    CompiledShapes::compile(source, true)?.expand_rules(&mut data, options)?;
    Ok(data.len())
}

fn refused(result: Result<usize, Error>) -> bool {
    match result {
        Err(Error::RuleLoad { message, link }) => {
            message == MESSAGE && link == "https://www.w3.org/TR/shacl-af/#condition"
        }
        Err(other) => panic!("another error: {other}"),
        Ok(_) => false,
    }
}

#[test]
fn a_condition_that_is_no_shape_stops_the_rule() {
    for rule in [TRIPLE, SPARQL] {
        for (condition, more) in [
            (":Nowhere", ""),
            ("[]", ""),
            ("'text'", ""),
            ("()", ""),
            ("(:C :Nowhere)", ":C a sh:NodeShape."),
            (":C, :Nowhere", ":C a sh:NodeShape."),
            (":C", ":C rdfs:label 'only a label'."),
            (":C", ":C a rdfs:Class."),
            (":C", ":C sh:deactivated true."),
            (":C", ":C sh:message 'only a message'."),
            ("[sh:path :q]", ""),
        ] {
            assert!(
                refused(apply(rule, condition, more, Options::default())),
                "{condition} {more}"
            );
        }
    }
}

#[test]
fn every_shape_is_a_condition() {
    for rule in [TRIPLE, SPARQL] {
        for (condition, more, added) in [
            (":C", ":C a sh:NodeShape.", 2),
            (":C", ":C a sh:NodeShape; sh:nodeKind sh:Literal.", 0),
            (":C", ":C a :Mine. :Mine rdfs:subClassOf sh:NodeShape.", 2),
            (":C", ":C sh:targetNode :z.", 2),
            (":C", ":Z a sh:NodeShape; sh:node :C.", 2),
            ("(:C [sh:nodeKind sh:IRI])", ":C a sh:NodeShape.", 2),
            ("[sh:nodeKind sh:IRI]", "", 2),
            ("[sh:nodeKind sh:Literal]", "", 0),
            ("[sh:property [sh:path :q; sh:minCount 1]]", "", 0),
            ("[sh:path :q; sh:minCount 1]", "", 0),
            ("[sh:sparql [sh:select 'SELECT $this { }']]", "", 0),
            (
                "<http://e/c>",
                "<http://e/c> <http://e/limit> 1. :K a sh:ConstraintComponent; \
                 sh:parameter [sh:path <http://e/limit>]; \
                 sh:validator [a sh:SPARQLAskValidator; sh:ask 'ASK { FILTER(false) }'].",
                0,
            ),
        ] {
            let result = apply(rule, condition, more, Options::default());
            assert_eq!(result.unwrap(), added, "{condition} {more}");
        }
    }
}

/// Section 2.1 of SHACL: the subject of a triple with a parameter as predicate is a shape.
#[test]
fn a_parameter_makes_a_shape_also_without_a_constraint() {
    let component = ":K a sh:ConstraintComponent; \
                     sh:parameter [sh:path <http://e/limit>], [sh:path <http://e/two>], \
                     [sh:path <http://e/extra>; sh:optional true]; \
                     sh:validator [a sh:SPARQLAskValidator; sh:ask 'ASK { FILTER(false) }'].";
    for (condition, more) in [
        ("[sh:closed false]", ""),
        ("[sh:path :q; sh:uniqueLang false]", ""),
        ("[sh:flags 'i']", ""),
        ("[sh:path :q; sh:qualifiedMinCount 0]", ""),
        ("[sh:path :q; sh:qualifiedValueShapesDisjoint true]", ""),
        ("[sh:subsetOf :r]", ""),
        ("[<http://e/extra> 1]", component),
        ("[<http://e/limit> 1]", component),
    ] {
        let added = apply(TRIPLE, condition, more, Options::default());
        assert_eq!(added.unwrap(), 2, "condition {condition}");
        let added = expand(&filtered(condition), more, Options::default());
        assert_eq!(added.unwrap(), 2, "filter {condition}");
    }
    assert!(refused(apply(
        TRIPLE,
        "[<http://e/other> 1]",
        component,
        Options::default()
    )));
}

/// Section 3.1 of the SHACL 1.2 Core draft. pySHACL refuses each of these.
#[test]
fn what_shacl_12_adds_makes_a_shape() {
    for (condition, more) in [
        (":C", ":C a sh:ShapeClass."),
        (":C", ":C a :Mine. :Mine rdfs:subClassOf sh:ShapeClass."),
        (":C", ":C sh:targetWhere [sh:nodeKind sh:IRI]."),
        (":C", ":Z a sh:NodeShape; sh:someValue :C."),
        (
            ":C",
            ":Z a sh:PropertyShape; sh:path :q; sh:reifierShape :C.",
        ),
    ] {
        let added = apply(TRIPLE, condition, more, Options::default());
        assert_eq!(added.unwrap(), 2, "condition {more}");
        let added = expand(&filtered(condition), more, Options::default());
        assert_eq!(added.unwrap(), 2, "filter {more}");
    }
}

/// A deliberate difference from the SHACL 1.2 draft, which takes each value of `sh:condition`
/// for a shape: then every node meets it. The case `rule-condition-only-named` of
/// shacl-conformance expects that. pySHACL reports an error, which shows a misspelled name.
#[test]
fn a_shape_that_only_a_condition_names_is_an_error() {
    let rule = "a sh:SPARQLRule; sh:condition :Nobody; \
                sh:construct 'CONSTRUCT { $this a <urn:Found> } WHERE {}'";
    assert!(refused(expand(rule, "", Options::default())));
    assert!(refused(expand(
        rule,
        ":Other a sh:NodeShape; sh:condition :Nobody.",
        Options::default()
    )));
}

#[test]
fn only_a_rule_that_is_applied_is_checked() {
    let selected = |focus: &str| Options {
        focus_nodes: vec![NamedNode::new_unchecked(focus).into()],
        ..Options::default()
    };
    let deactivated = format!("{TRIPLE}; sh:deactivated true");
    assert_eq!(
        apply(&deactivated, ":Nowhere", "", Options::default()).unwrap(),
        0
    );
    assert_eq!(
        apply(TRIPLE, ":Nowhere", "", selected("urn:other")).unwrap(),
        0
    );
    assert!(refused(apply(TRIPLE, ":Nowhere", "", selected("urn:a"))));
}

fn filtered(filter: &str) -> String {
    format!(
        "a sh:TripleRule; sh:subject sh:this; sh:predicate :p; \
         sh:object [sh:filterShape {filter}; sh:nodes :o]"
    )
}

#[test]
fn a_filter_that_is_no_shape_stops_the_rule() {
    for (filter, more, name) in [
        (":Nowhere", "", "<urn:Nowhere>"),
        (
            ":C",
            ":C a <http://www.w3.org/2000/01/rdf-schema#Class>.",
            "<urn:C>",
        ),
        ("()", "", "<http://www.w3.org/1999/02/22-rdf-syntax-ns#nil>"),
    ] {
        match expand(&filtered(filter), more, Options::default()) {
            Err(Error::Runtime(message)) => assert_eq!(
                message,
                format!(
                    "The sh:filterShape {name} is not a SHACL Shape in this SHACL Shapes file."
                )
            ),
            other => panic!("{filter}: {other:?}"),
        }
    }
    assert!(expand(&filtered("[]"), "", Options::default()).is_err());
    for (filter, more, added) in [
        (":C", ":C a sh:NodeShape.", 2),
        ("[sh:nodeKind sh:IRI]", "", 2),
        ("[sh:nodeKind sh:Literal]", "", 0),
    ] {
        assert_eq!(
            expand(&filtered(filter), more, Options::default()).unwrap(),
            added
        );
    }
}

#[test]
fn a_filter_is_found_in_every_part_of_an_expression() {
    for expression in [
        "[sh:union (:q [sh:filterShape :Nowhere; sh:nodes :o])]",
        "[sh:intersection ([sh:filterShape :Nowhere; sh:nodes :o] :o)]",
        "[sh:filterShape [sh:nodeKind sh:IRI]; sh:nodes [sh:filterShape :Nowhere; sh:nodes :o]]",
        "[<http://e/f> ([sh:filterShape :Nowhere; sh:nodes :o])]",
    ] {
        let rule =
            format!("a sh:TripleRule; sh:subject sh:this; sh:predicate :p; sh:object {expression}");
        let function = "<http://e/f> a sh:SPARQLFunction; sh:select 'SELECT ($x AS ?y) { }'; \
                        sh:parameter [sh:path <http://e/x>].";
        match expand(&rule, function, Options::default()) {
            Err(Error::Runtime(message)) => assert!(message.contains("<urn:Nowhere>"), "{message}"),
            other => panic!("{expression}: {other:?}"),
        }
    }
}

#[test]
fn a_filter_that_is_no_shape_stops_a_constraint() {
    let conforms = |filter: &str| -> Result<bool, Error> {
        let source = IndexedShapesSource::parse_graph(
            &format!(
                "@prefix : <urn:>. @prefix sh: <http://www.w3.org/ns/shacl#>. \
                 :S a sh:NodeShape; sh:targetNode :a; \
                 sh:expression [sh:filterShape {filter}; sh:nodes true]."
            ),
            RdfSyntax::Turtle,
            None,
        )?;
        Ok(CompiledShapes::compile(source, true)?
            .validate(&mut Dataset::new(), Options::default())?
            .conforms)
    };
    assert!(matches!(conforms(":Nowhere"), Err(Error::Runtime(_))));
    assert!(conforms("[sh:nodeKind sh:Literal]").unwrap());
}
