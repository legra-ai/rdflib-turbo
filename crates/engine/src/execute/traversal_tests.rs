use super::*;
use crate::path::Path;

#[test]
fn traversal_cache_retention_is_bounded() {
    let mut evaluation = Evaluation::new(15);
    let path = Path::OneOrMore(Box::new(Path::Predicate(iri("urn:", "p"))));
    let data = Dataset::new();
    for index in 0..1025 {
        let focus = Term::from(iri("urn:node:", &index.to_string()));
        assert!(evaluation.values(&path, &data, &focus).unwrap().is_empty());
        assert!(evaluation.path_values.len() <= 1024);
    }
    let focus = Term::from(iri("urn:", "wide"));
    assert!(
        !evaluation
            .path_values
            .insert((path.clone(), focus), Vec::new(), 32769)
    );
    evaluation.clear_traversals();
    assert_eq!(evaluation.path_values.len(), 0);
    assert_eq!(evaluation.path_values.terms(), 0);
}

#[test]
fn property_paths_are_reused_only_until_the_phase_changes() {
    let mut evaluation = Evaluation::new(15);
    let path = Path::OneOrMore(Box::new(Path::Predicate(iri("urn:", "next"))));
    let focus = Term::from(iri("urn:", "s"));
    let mut data = parse(
        "<urn:s> <urn:next> <urn:t> .",
        oxigraph::io::RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let reads = || super::path_closure::STEP_READS.with(std::cell::Cell::get);
    super::path_closure::STEP_READS.with(|count| count.set(0));
    assert_eq!(evaluation.values(&path, &data, &focus).unwrap().len(), 1);
    assert_eq!(evaluation.values(&path, &data, &focus).unwrap().len(), 1);
    // <urn:s> and <urn:t> are each read once.
    assert_eq!(reads(), 2);
    data.insert(
        Quad::new(
            iri("urn:", "t"),
            iri("urn:", "next"),
            iri("urn:", "u"),
            GraphName::DefaultGraph,
        )
        .as_ref(),
    );
    evaluation.clear_traversals();
    assert_eq!(evaluation.values(&path, &data, &focus).unwrap().len(), 2);
    assert_eq!(reads(), 5);
}

#[test]
fn class_membership_survives_path_cache_turnover() {
    // 4,000 focus nodes fill the path cache several times over; their inverse
    // values are 40 teams. Each (team, class) membership is resolved once.
    let mut text = String::new();
    for team in 0..40 {
        text.push_str(&format!("<urn:t{team}> a <urn:Team> .\n"));
    }
    for person in 0..4000 {
        text.push_str(&format!(
            "<urn:t{}> <urn:member> <urn:p{person}> .\n",
            person % 40
        ));
    }
    let data = parse(&text, oxigraph::io::RdfFormat::Turtle, None).unwrap();
    let path = Path::Inverse(Box::new(Path::Predicate(iri("urn:", "member"))));
    let class = Term::from(iri("urn:", "Team"));
    let mut evaluation = Evaluation::new(15);
    super::evaluation::MEMBERSHIP_PROBES.with(|count| count.set(0));
    for person in 0..4000 {
        let focus = Term::from(iri("urn:p", &person.to_string()));
        let values = evaluation.values(&path, &data, &focus).unwrap();
        assert_eq!(values.len(), 1);
        for slot in values.slots() {
            assert!(evaluation.is_instance(&data, slot.term(), &class).unwrap());
        }
    }
    let probes = super::evaluation::MEMBERSHIP_PROBES.with(std::cell::Cell::get);
    assert!(
        probes <= 40,
        "{probes} membership probes for 40 distinct values"
    );
}

#[test]
fn class_membership_follows_subclasses_within_and_beyond_the_closure_limit() {
    let mut text = String::from(
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
         <urn:C> rdfs:subClassOf <urn:B> . <urn:B> rdfs:subClassOf <urn:A> .\n\
         <urn:x> a <urn:C> . <urn:y> a <urn:other> . <urn:z> <urn:p> \"1\" .\n",
    );
    for index in 0..4200 {
        text.push_str(&format!("<urn:wide{index}> rdfs:subClassOf <urn:Wide> .\n"));
    }
    text.push_str("<urn:w> a <urn:wide4199> .\n");
    let data = parse(&text, oxigraph::io::RdfFormat::Turtle, None).unwrap();
    let mut evaluation = Evaluation::new(15);
    let term = |name: &str| Term::from(iri("urn:", name));
    for (value, class, expected) in [
        (term("x"), term("A"), true),
        (term("x"), term("C"), true),
        (term("y"), term("A"), false),
        (Term::from(Literal::from(1)), term("A"), false),
        (term("w"), term("Wide"), true),
        (term("x"), term("Wide"), false),
    ] {
        for _ in 0..2 {
            assert_eq!(
                evaluation.is_instance(&data, &value, &class).unwrap(),
                expected,
                "{value} a {class}"
            );
        }
    }
}

#[test]
fn a_class_beyond_the_instance_budget_is_probed_once_per_value() {
    let data = parse(
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
         <urn:Sub> rdfs:subClassOf <urn:A> .\n\
         <urn:a> a <urn:A> . <urn:b> a <urn:A> . <urn:c> a <urn:Sub> . <urn:d> a <urn:B> .\n",
        oxigraph::io::RdfFormat::Turtle,
        None,
    )
    .unwrap();
    let mut evaluation = Evaluation::new(15);
    evaluation.class_memberships = super::class_membership::ClassMemberships::with_budget(2);
    let class = Term::from(iri("urn:", "A"));
    super::evaluation::MEMBERSHIP_PROBES.with(|count| count.set(0));
    for _ in 0..3 {
        for (name, expected) in [("a", true), ("b", true), ("c", true), ("d", false)] {
            let value = Term::from(iri("urn:", name));
            assert_eq!(
                evaluation.is_instance(&data, &value, &class).unwrap(),
                expected
            );
        }
    }
    assert_eq!(membership_probes(), 4);
}

fn membership_probes() -> usize {
    super::evaluation::MEMBERSHIP_PROBES.with(std::cell::Cell::get)
}

#[test]
fn a_frequently_probed_class_reads_its_instances_once_within_the_budget() {
    let mut text = String::new();
    for index in 0..1000 {
        text.push_str(&format!("<urn:i{index}> a <urn:A> .\n"));
    }
    let data = parse(&text, oxigraph::io::RdfFormat::Turtle, None).unwrap();
    let class = Term::from(iri("urn:", "A"));
    for (budget, expected_probes) in [(131_072, 128), (999, 1000)] {
        let mut evaluation = Evaluation::new(15);
        evaluation.class_memberships =
            super::class_membership::ClassMemberships::with_budget(budget);
        super::evaluation::MEMBERSHIP_PROBES.with(|count| count.set(0));
        for index in (0..1000).chain(0..1000) {
            let value = Term::from(iri("urn:i", &index.to_string()));
            assert!(evaluation.is_instance(&data, &value, &class).unwrap());
        }
        assert!(
            !evaluation
                .is_instance(&data, &Term::from(iri("urn:", "absent")), &class)
                .unwrap()
        );
        assert_eq!(
            membership_probes(),
            expected_probes + usize::from(budget == 999)
        );
    }
}
