use super::*;
use oxigraph::io::{RdfFormat, RdfParser};
use oxrdf::GeneralizedDataset;

fn dataset(source: &str) -> GeneralizedDataset {
    RdfParser::from_format(RdfFormat::Turtle)
        .for_slice(source.as_bytes())
        .map(|q| q.unwrap())
        .collect()
}

/// The values of every cell of a complete list, and nothing for another list.
fn checked_list(data: &GeneralizedDataset, head: &Term) -> Result<Vec<Term>> {
    let mut data = data.clone();
    let list = RdfList::read(&data.transaction(), head, 4300)?;
    Ok(match list.complete() {
        Some(_) => list
            .cells()
            .iter()
            .flat_map(|cell| cell.values.iter().cloned())
            .collect(),
        None => Vec::new(),
    })
}

#[test]
fn rdf_lists_need_every_cell_and_reject_cycles() {
    let head: Term = NamedNode::new("urn:head").unwrap().into();
    assert!(
        checked_list(&GeneralizedDataset::new(), &iri(RDF, "nil").into())
            .unwrap()
            .is_empty()
    );
    let valid = dataset(
        "<urn:head> <http://www.w3.org/1999/02/22-rdf-syntax-ns#first> <urn:a>; <http://www.w3.org/1999/02/22-rdf-syntax-ns#rest> <http://www.w3.org/1999/02/22-rdf-syntax-ns#nil> .",
    );
    assert_eq!(
        checked_list(&valid, &head).unwrap(),
        vec![Term::from(NamedNode::new("urn:a").unwrap())]
    );
    for source in [
        "<urn:head> <http://www.w3.org/1999/02/22-rdf-syntax-ns#first> <urn:a> .",
        "<urn:head> <http://www.w3.org/1999/02/22-rdf-syntax-ns#first> <urn:a>; <http://www.w3.org/1999/02/22-rdf-syntax-ns#rest> <urn:a>, <urn:b> .",
        "<urn:head> <http://www.w3.org/1999/02/22-rdf-syntax-ns#rest> <http://www.w3.org/1999/02/22-rdf-syntax-ns#nil> .",
    ] {
        assert!(
            checked_list(&dataset(source), &head).unwrap().is_empty(),
            "complete: {source}"
        );
    }
    let cycle = dataset(
        "<urn:head> <http://www.w3.org/1999/02/22-rdf-syntax-ns#first> <urn:a>; <http://www.w3.org/1999/02/22-rdf-syntax-ns#rest> <urn:head> .",
    );
    assert!(
        checked_list(&cycle, &head)
            .unwrap_err()
            .to_string()
            .contains("List contains a recursive rdf:rest reference")
    );
    assert!(
        checked_list(&valid, &Literal::new_simple_literal("head").into())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_list_keeps_every_value_of_a_cell_in_any_order() {
    let input = dataset(
        "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
         <urn:left> rdf:first <urn:a>, <urn:b> ; rdf:rest rdf:nil .
         <urn:right> rdf:first <urn:b>, <urn:a> ; rdf:rest rdf:nil .",
    );
    let expected: HashSet<Term> = ["urn:a", "urn:b"]
        .map(|name| NamedNode::new(name).unwrap().into())
        .into();
    for head in ["left", "right"] {
        let head = NamedNode::new(format!("urn:{head}")).unwrap().into();
        let values = checked_list(&input, &head).unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values.into_iter().collect::<HashSet<_>>(), expected);
    }
}

#[test]
fn a_search_visits_each_cell_once_and_only_on_ways_to_the_end() {
    // Two ways lead to :c, and :dead has no end.
    let input = dataset(
        "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
         <urn:a> rdf:first 1 ; rdf:rest <urn:b1>, <urn:b2>, <urn:dead> .
         <urn:b1> rdf:first 2 ; rdf:rest <urn:c> . <urn:b2> rdf:first 3 ; rdf:rest <urn:c> .
         <urn:c> rdf:first 4 ; rdf:rest rdf:nil . <urn:dead> rdf:first 5 .",
    );
    let mut data = input.clone();
    let head = NamedNode::new("urn:a").unwrap().into();
    let list = RdfList::read(&data.transaction(), &head, 4300).unwrap();
    let mut visited = Vec::new();
    let found = list
        .accepts_rest(|cell| {
            visited.push(cell.node.to_string());
            Ok(cell.node.to_string() != "<urn:c>")
        })
        .unwrap();
    assert!(!found);
    visited.sort();
    assert_eq!(visited, ["<urn:b1>", "<urn:b2>", "<urn:c>"]);
    assert_eq!(list.after(0).count(), 4);
}
