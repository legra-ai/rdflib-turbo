use super::may_call;

const FUNCTION: &str = "http://example.org/ns#f-1";

#[test]
fn every_way_to_write_a_call_is_found() {
    for call in [
        "<http://example.org/ns#f-1>(1)",
        "ex:f-1(1)",
        "ex:f-1 (1)",
        ":f-1\t\n(1)",
        "ex:f-1 # a comment (\n # and another\n (1)",
        "ex:f\\-1(1)",
        "ex:f-1\n(1)",
        "ex:f-1\r\n  # a comment\r\n(1)",
        "ex:f-1# a comment\r(1)",
        "<ns#f-1>\n# a comment\n(1)",
        "whole:(1)",
        "ex:ns#f-1(1) ex:1(1)",
        "BASE <http://example.org/> SELECT * { FILTER(<ns#f-1> (1)) }",
        "PREFIX p: <http://example.org/ns#f> SELECT * { FILTER(p:-1(1)) }",
        "PREFIX p: <http://example.org/n> SELECT * { FILTER(p:s\\#f-1(1)) }",
        "BASE <http://example.org/ns> SELECT * { FILTER(<#f-1>(1)) }",
        "BASE <http://example.org/x/y> SELECT * { FILTER(<../ns#f-1>(1)) }",
        "BASE <http://example.org/n\\u0073#f-1> SELECT * { FILTER(<>(1)) }",
        "BASE <http://example.org/> BASE <ns#f-1> SELECT * { FILTER(<>(1)) }",
        "<./ns#f-1>(1)",
        "<http://example.org/x/../ns#f-1>(1)",
        "ex:\\u0066-1(1)",
        "<http://example.org/ns#\\U00000066-1>(1)",
        "!ex:f-1(1)",
    ] {
        assert!(may_call(call, FUNCTION), "{call}");
    }
}

#[test]
fn a_text_without_a_call_is_none() {
    for text in [
        "",
        "f-1(1)",
        "ex:g(1)",
        "ex:f-1",
        "ex:f-1 ex:p 1 . (1)",
        "PREFIX ex: <http://example.org/ns#> SELECT $this { $this ex:p ?o FILTER(xsd:integer(?o) > 1) }",
        "?a < ?b && (?c > (1))",
        "ex:f-1 # (",
    ] {
        assert!(!may_call(text, FUNCTION), "{text}");
    }
}
