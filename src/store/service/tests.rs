use spargebra::SparqlParser;

#[test]
fn a_service_inside_another_one_is_only_in_the_text_of_the_outer_one() {
    let inner = "{ ?s ?p ?o SERVICE <urn:c> { ?s ?p ?o } }";
    let outer = format!("{{ SERVICE <urn:b> {inner} FILTER EXISTS {{ SERVICE <urn:d> {{ }} }} }}");
    let query = format!("SELECT * {{ SERVICE <urn:a> {outer} SERVICE <urn:e> {{ ?s ?p ?o }} }}");
    let (_, calls) = SparqlParser::new()
        .parse_query_with_services(&query)
        .unwrap();
    let texts = calls
        .iter()
        .map(|call| (call.name.to_string(), call.pattern.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        texts,
        [
            ("<urn:a>".to_owned(), outer.as_str()),
            ("<urn:e>".to_owned(), "{ ?s ?p ?o }"),
        ]
    );
}
