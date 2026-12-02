//! Versioned requests are bounded, canonical and distinct from activation.

use turbo_conformance::{ParseError, Request};

const COMPAT: &str = "compat=rdflib@7.6.0,owlrl@7.6.2,pyshacl@0.40.2";

#[test]
fn current_is_existing_behaviour_without_a_standards_claim() {
    let request = Request::parse("current").unwrap();
    assert_eq!(request.kind(), "current");
    assert_eq!(request.canonical(), "current");
    assert!(request.require_available().is_ok());
    assert_eq!(request.specifications().count(), 0);
}

#[test]
fn compatibility_requires_a_complete_known_bundle_and_canonicalizes_order() {
    let request = Request::parse("compat= pyshacl@0.40.2 , rdflib@7.6.0 , owlrl@7.6.2 ").unwrap();
    assert_eq!(request.kind(), "compatibility");
    assert_eq!(request.canonical(), COMPAT);
    assert!(request.require_available().is_err());
    for bad in [
        "compat=rdflib@7.6.0",
        "compat=rdflib@7.6.0,rdflib@7.6.0",
        "compat=other@1.0.0",
        "compat=rdflib@latest,owlrl@7.6.2,pyshacl@0.40.2",
    ] {
        assert!(Request::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn ascii_separator_whitespace_is_consistent_across_selection_families() {
    let compact = Request::parse(COMPAT).unwrap();
    let spaced =
        Request::parse(" \tcompat \t= pyshacl @ 0.40.2 , owlrl @ 7.6.2 , rdflib @ 7.6.0 \n")
            .unwrap();
    assert_eq!(compact, spaced);
    assert_eq!(
        Request::parse(" rdf \t= 1.1 ").unwrap().canonical(),
        "rdf=1.1"
    );
    assert!(Request::parse("rdf=\u{a0}1.1").is_err());
}

#[test]
fn standards_are_dated_independent_and_never_implicitly_enabled() {
    let original = "shacl-core=1.2@2026-11-26; sparql-query=1.2@2026-12-01; rdf=1.2@2026-11-16";
    let request = Request::parse(original).unwrap();
    assert_eq!(request.original(), original);
    assert_eq!(
        request.canonical(),
        "rdf=1.2@2026-11-16;sparql-query=1.2@2026-12-01;shacl-core=1.2@2026-11-26"
    );
    assert_eq!(request.kind(), "standards");
    let specs: Vec<_> = request.specifications().collect(); // bounded: closed nine-module vocabulary.
    assert_eq!(specs.len(), 3);
    assert!(
        specs
            .iter()
            .all(|spec| spec.document.starts_with("https://www.w3.org/TR/2026/"))
    );
    assert!(!specs.iter().any(|spec| spec.module == "rdfs"));
    assert!(request.require_available().is_err());
}

#[test]
fn rejects_ambiguous_unversioned_or_malformed_profiles() {
    for bad in [
        "",
        " ",
        "latest",
        "strict",
        "full",
        "current;",
        "rdf=1.1;rdf=1.1",
        "rdf=1.2",
        "rdf=1.2@latest",
        "rdf=1.2@2026-11-17",
        "rdf = 1.1;",
        "rdf=1.1;;rdfs=1.1",
        "RDF=1.1",
        "rdf=1.1=extra",
        "unknown=1.1",
        "compat=rdflib@7.6.0;rdf=1.1",
        "rdf=1.1;compat=x",
        "rdf=1.1;shacl=1.2",
        "rdf=1.1;owl=anything",
    ] {
        assert!(Request::parse(bad).is_err(), "accepted {bad:?}");
    }
}

#[test]
fn caps_utf8_bytes_before_parsing_or_trimming() {
    assert!(matches!(
        Request::parse(&"x".repeat(1025)),
        Err(ParseError::TooLong)
    ));
    assert!(matches!(
        Request::parse(&"é".repeat(513)),
        Err(ParseError::TooLong)
    ));
    assert!(matches!(
        Request::parse(&format!("{}current", " ".repeat(1024))),
        Err(ParseError::TooLong)
    ));
    assert!(!matches!(
        Request::parse(&"x".repeat(1024)),
        Err(ParseError::TooLong)
    ));
}

#[test]
fn rejects_missing_dependencies_and_rdf12_construction_in_rdf11() {
    for bad in [
        "rdfs=1.1",
        "sparql-query=1.1",
        "rdf=1.1;sparql-query=1.2@2026-12-01",
        "rdf=1.1;shacl-core=1.2@2026-11-26",
        "rdf=1.1;shacl-sparql=1.0",
        "rdf=1.2@2026-11-16;shacl-inference=1.2@2026-11-23",
    ] {
        assert!(Request::parse(bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn all_registered_modules_resolve_their_documents_without_claiming_availability() {
    let profiles = [
        "rdf=1.1;rdfs=1.1;owl=2-rl;sparql-query=1.1;sparql-update=1.1;shacl-core=1.0;shacl-sparql=1.0;shacl-af=2017-06-08",
        "rdf=1.2@2026-11-16;rdfs=1.2@2026-09-24;sparql-query=1.2@2026-12-01;sparql-update=1.2@2026-11-25;shacl-core=1.2@2026-11-26;shacl-sparql=1.2@2026-11-19;shacl-inference=1.2@2026-11-23",
    ];
    for profile in profiles {
        let request = Request::parse(profile).unwrap();
        assert!(request.require_available().is_err());
        assert_eq!(Request::parse(&request.canonical()).unwrap(), request);
        assert!(
            request
                .specifications()
                .all(|spec| spec.document.contains("www.w3.org"))
        );
    }
}
