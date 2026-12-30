//! Values that differ only in the case of a language tag are one value (ADR 0097).
//!
//! In the order of their texts, capitals come first. So `"x"@de` lies between `"x"@EN`
//! and `"x"@en`, and `"x"@Fr` too: equal values are not next to each other. All data
//! here has such neighbours. What counts is what the same data gives with all tags in
//! lower case.
use super::*;
use crate::path::Path;

/// In the order of their texts. The first and the last two are equal.
const TAGS: [&str; 5] = ["EN", "Fr", "de", "eN", "en"];

fn data(text: &str) -> Dataset {
    crate::parse_graph(
        &format!("@prefix e: <urn:e:> . {text}"),
        crate::RdfSyntax::Turtle,
        None,
    )
    .unwrap()
}

fn tagged(text: &str, tag: &str) -> Term {
    Literal::new_language_tagged_literal(text, tag)
        .unwrap()
        .into()
}

fn in_lower_case(term: Term) -> Term {
    match term {
        Term::Literal(literal) => literal.with_lower_case_language().into(),
        term => term,
    }
}

fn lower_case(data: &Dataset) -> Dataset {
    data.iter()
        .map(|quad| {
            let mut quad = quad.into_owned();
            quad.object = in_lower_case(quad.object);
            quad
        })
        .collect()
}

fn texts(values: &[Term]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

fn report(data: &mut Dataset, shapes: &str) -> ValidationReport {
    let shapes = crate::IndexedShapesSource::parse_graph(
        &format!("@prefix e: <urn:e:> . @prefix sh: <{SH}> . {shapes}"),
        crate::RdfSyntax::Turtle,
        None,
    )
    .unwrap();
    CompiledShapes::compile(shapes, false)
        .unwrap()
        .validate(data, Options::default())
        .unwrap()
}

/// The focus node, component and value of every result, as texts.
fn results(report: &ValidationReport) -> Vec<[String; 3]> {
    let severity = iri(SH, "resultSeverity");
    let mut rows: Vec<_> = report
        .graph
        .iter()
        .filter(|quad| quad.predicate == severity.as_ref())
        .map(|quad| {
            ["focusNode", "sourceConstraintComponent", "value"].map(|name| {
                let predicate = iri(SH, name);
                report
                    .graph
                    .quads_for_subject(quad.subject)
                    .find(|other| other.predicate == predicate.as_ref())
                    .map_or_else(String::new, |other| other.object.to_string())
            })
        })
        .collect();
    rows.sort();
    rows
}

const NAME_OR_LABEL: &str = "sh:path [ sh:alternativePath ( e:name e:label ) ]";

fn conforms(constraint: &str) -> bool {
    let mut data = data(r#"e:s e:name "Colour"@EN, "Colour"@de ; e:label "Colour"@en ."#);
    let shapes = format!("e:S sh:targetNode e:s ; {NAME_OR_LABEL} ; {constraint} .");
    report(&mut data, &shapes).conforms
}

#[test]
fn min_count_counts_equal_values_once() {
    assert!(conforms("sh:minCount 2"));
    assert!(!conforms("sh:minCount 3"));
}

#[test]
fn max_count_counts_equal_values_once() {
    assert!(conforms("sh:maxCount 2"));
    assert!(!conforms("sh:maxCount 1"));
}

#[test]
fn qualified_min_count_counts_equal_values_once() {
    let english = |count: u8| {
        conforms(&format!(
            "sh:qualifiedMinCount {count} ; sh:qualifiedValueShape [ sh:languageIn ( \"en\" ) ]"
        ))
    };
    assert!(english(1));
    assert!(!english(2));
}

#[test]
fn unique_lang_sees_equal_values_once() {
    assert!(conforms("sh:uniqueLang true"));
}

#[test]
fn the_first_spelling_of_a_value_stays() {
    let data = data(r#"e:s e:name "x"@EN, "x"@de ; e:label "x"@en, "x"@Fr ."#);
    let focus = iri("urn:e:", "s").into();
    let [name, label] = ["name", "label"].map(|name| Path::Predicate(iri("urn:e:", name)));
    for (path, english) in [([&name, &label], "\"x\"@EN"), ([&label, &name], "\"x\"@en")] {
        let path = Path::Alternative(path.map(Clone::clone).to_vec());
        let mut expected = vec!["\"x\"@Fr", "\"x\"@de", english];
        expected.sort_unstable();
        assert_eq!(texts(&path.values(&data, &focus).unwrap()), expected);
    }
}

#[test]
fn a_closure_shows_the_spelling_that_its_own_focus_node_leads_to() {
    let data = data(
        r#"e:a e:p "x"@EN, "x"@de . e:b e:p "x"@en, "x"@Fr .
        e:near e:p "x"@en, e:a . e:far e:p e:a, e:b ."#,
    );
    let step = || Box::new(Path::Predicate(iri("urn:e:", "p")));
    for path in [Path::OneOrMore(step()), Path::ZeroOrMore(step())] {
        // Hash maps have another order each time, and the values must not.
        for _ in 0..8 {
            let mut evaluation = Evaluation::new(15);
            for (focus, english) in [
                ("a", "\"x\"@EN"),
                ("b", "\"x\"@en"),
                // The nearest one, and of two at the same distance the first in the
                // order of their texts.
                ("near", "\"x\"@en"),
                ("far", "\"x\"@EN"),
            ] {
                let focus = iri("urn:e:", focus).into();
                for values in [
                    path.values(&data, &focus).unwrap(),
                    evaluation.values(&path, &data, &focus).unwrap().to_vec(),
                ] {
                    let found: Vec<_> = texts(&values)
                        .into_iter()
                        .filter(|text| text.eq_ignore_ascii_case("\"x\"@en"))
                        .collect();
                    assert_eq!(found, [english], "{focus}");
                }
            }
        }
    }
}

#[test]
fn a_focus_node_that_is_a_value_too_keeps_its_own_spelling() {
    let data = data("e:a e:p e:b .");
    let step = || Box::new(Path::Predicate(iri("urn:e:", "p")));
    let mut evaluation = Evaluation::new(15);
    for path in [Path::ZeroOrOne(step()), Path::ZeroOrMore(step())] {
        for tag in ["EN", "en", "eN", "EN"] {
            let focus = tagged("x", tag);
            let values = evaluation.values(&path, &data, &focus).unwrap();
            assert_eq!(texts(&values), [focus.to_string()]);
        }
    }
}

/// A repeatable source of small numbers.
struct Choices(u64);

impl Choices {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((self.0 >> 33) as usize) % bound
    }

    /// Two predicates over a few nodes. Each text comes in all spellings.
    fn graph(&mut self) -> Dataset {
        let mut statements = Vec::new();
        for text in ["x", "y"] {
            for tag in TAGS {
                for _ in 0..2 {
                    let (subject, name) = (self.below(8), ["p", "q"][self.below(2)]);
                    statements.push(format!("e:n{subject} e:{name} \"{text}\"@{tag} ."));
                }
            }
        }
        for _ in 0..14 {
            let (subject, object) = (self.below(8), self.below(8));
            let name = ["p", "q"][self.below(2)];
            statements.push(format!("e:n{subject} e:{name} e:n{object} ."));
        }
        // Which spelling of a statement comes first is random too.
        for at in (1..statements.len()).rev() {
            statements.swap(at, self.below(at + 1));
        }
        data(&statements.join("\n"))
    }
}

fn paths() -> Vec<Path> {
    let [p, q] = ["p", "q"].map(|name| Path::Predicate(iri("urn:e:", name)));
    let more = |path: &Path| Path::ZeroOrMore(Box::new(path.clone()));
    let either = Path::Alternative(vec![p.clone(), q.clone()]);
    vec![
        p.clone(),
        either.clone(),
        Path::Alternative(vec![q.clone(), p.clone()]),
        Path::Sequence(vec![p.clone(), q.clone()]),
        Path::Sequence(vec![more(&p), q.clone()]),
        Path::Sequence(vec![either.clone(), either.clone()]),
        Path::ZeroOrOne(Box::new(either.clone())),
        Path::OneOrMore(Box::new(p.clone())),
        more(&either),
        Path::OneOrMore(Box::new(Path::Sequence(vec![p.clone(), more(&q)]))),
        Path::Alternative(vec![Path::Sequence(vec![more(&p), p.clone()]), q]),
        Path::Sequence(vec![Path::Inverse(Box::new(p)), either]),
    ]
}

#[test]
fn random_paths_give_the_values_that_lower_case_tags_give() {
    for seed in 0..60 {
        let data = Choices(seed).graph();
        let plain = lower_case(&data);
        for path in paths() {
            let mut evaluations = [Evaluation::new(15), Evaluation::new(15)];
            for node in 0..8 {
                let focus = iri("urn:e:n", &node.to_string()).into();
                let found = path.values(&data, &focus).unwrap();
                let mut folded: Vec<_> = found.iter().cloned().map(in_lower_case).collect();
                crate::observed_values::sort_rendered(&mut folded);
                assert_eq!(
                    texts(&folded),
                    texts(&path.values(&plain, &focus).unwrap()),
                    "seed {seed} at {focus}"
                );
                // With and without a memo, and again: the same spellings.
                for evaluation in &mut evaluations {
                    let again = evaluation.values(&path, &data, &focus).unwrap();
                    assert_eq!(texts(&again), texts(&found), "seed {seed} at {focus}");
                }
            }
        }
    }
}

#[test]
fn random_reports_are_those_of_lower_case_tags() {
    let paths = [
        "e:p",
        "[ sh:alternativePath ( e:p e:q ) ]",
        "[ sh:oneOrMorePath e:p ]",
        "[ sh:zeroOrMorePath [ sh:alternativePath ( e:q e:p ) ] ]",
        "( e:p e:q )",
        "[ sh:zeroOrOnePath e:q ]",
    ];
    let constraints = [
        "sh:minCount 3",
        "sh:maxCount 2",
        "sh:uniqueLang true",
        "sh:qualifiedMinCount 2 ; sh:qualifiedValueShape [ sh:languageIn ( \"en\" ) ]",
        "sh:qualifiedMaxCount 1 ; sh:qualifiedValueShape [ sh:languageIn ( \"EN\" \"de\" ) ]",
        "sh:in ( \"x\"@eN \"y\"@DE e:n1 )",
        "sh:hasValue \"x\"@eN",
        "sh:equals e:q",
        "sh:disjoint e:q",
        "sh:nodeKind sh:IRI",
        "sh:not [ sh:hasValue \"y\"@fR ]",
    ];
    let mut shapes = String::new();
    for path in paths {
        for constraint in constraints {
            shapes.push_str(&format!(
                "[] sh:targetSubjectsOf e:p, e:q ; sh:path {path} ; {constraint} .\n"
            ));
        }
    }
    shapes.push_str("[] sh:targetObjectsOf e:p, e:q ; sh:in ( \"x\"@EN \"y\"@en ) .\n");
    for seed in 0..12 {
        let mut data = Choices(seed).graph();
        let mut plain = lower_case(&data);
        let expected = results(&report(&mut plain, &shapes));
        let found = report(&mut data, &shapes);
        let mut folded: Vec<_> = results(&found)
            .into_iter()
            .map(|row| {
                row.map(|text| match text.rsplit_once("\"@") {
                    Some((value, tag)) => format!("{value}\"@{}", tag.to_ascii_lowercase()),
                    None => text,
                })
            })
            .collect();
        folded.sort();
        assert!(!expected.is_empty());
        assert_eq!(folded, expected, "seed {seed}");
    }
}
