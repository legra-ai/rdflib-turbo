use super::HtmlFragment;

/// The lexical form of one corpus row, stored as UTF-8 hex.
fn decode(hex: &str) -> String {
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn strict_parsing_matches_html5rdf_on_the_differential_corpus() {
    let mut rows = 0;
    let mut disagreements = Vec::new();
    for row in include_str!("../tests/fixtures/html_literal_strict.tsv").lines() {
        if row.starts_with('#') {
            continue;
        }
        let (expected, hex) = row.split_once('\t').unwrap();
        let lexical = decode(hex);
        let expected = expected == "1";
        rows += 1;
        if HtmlFragment::parses_strictly(&lexical) != expected {
            disagreements.push((expected, lexical));
        }
    }
    assert!(rows > 16_000, "{rows} corpus rows");
    assert!(disagreements.is_empty(), "{disagreements:#?}");
}

#[test]
fn error_free_fragments_parse_and_any_error_rejects() {
    for (lexical, parses) in [
        ("<p>Hello</p>", true),
        ("a &amp; b &#65; &#x41;", true),
        ("<img src=x alt='y'>", true),
        ("<b>", false),
        ("&;", false),
        ("<!-- a -- b -->", false),
        ("<b x=a=b>y</b>", false),
        ("a\u{1}b", false),
    ] {
        assert_eq!(HtmlFragment::parses_strictly(lexical), parses, "{lexical}");
    }
}

#[test]
fn named_references_are_exactly_html5rdfs_entities() {
    let mut expected = 0;
    for row in include_str!("../tests/fixtures/html5rdf_entities.tsv").lines() {
        if row.starts_with('#') {
            continue;
        }
        let (name, code_points) = row.split_once('\t').unwrap();
        let code_points: Vec<u32> = code_points
            .split(' ')
            .map(|code_point| code_point.parse().unwrap())
            .collect();
        let (first, second) = web_atoms::NAMED_ENTITIES[name];
        let native: Vec<u32> = [first, second].into_iter().filter(|&c| c != 0).collect();
        assert_eq!(native, code_points, "{name}");
        expected += 1;
    }
    let native = web_atoms::NAMED_ENTITIES
        .values()
        .filter(|(first, _)| *first != 0)
        .count();
    assert_eq!(native, expected);
}
