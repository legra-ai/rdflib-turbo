//! The functions that a query calls by their IRI, wherever an expression can be.
use crate::algebra::{
    AggregateExpression, Expression, Function, GraphPattern, OrderExpression,
};
use crate::{GraphUpdateOperation, Query, Update};
use oxrdf::NamedNode;

type Visit<'a, 'v> = &'v mut dyn FnMut(&'a NamedNode);

impl Query {
    /// Visit each function that this query calls by its IRI, once for each call.
    pub fn visit_called_functions<'a>(&'a self, visit: Visit<'a, '_>) {
        match self {
            Self::Select { pattern, .. }
            | Self::Construct { pattern, .. }
            | Self::Describe { pattern, .. }
            | Self::Ask { pattern, .. } => pattern.visit_called_functions(visit),
        }
    }
}

impl Update {
    /// Visit each function that this update calls by its IRI, once for each call.
    pub fn visit_called_functions<'a>(&'a self, visit: Visit<'a, '_>) {
        for operation in &self.operations {
            match operation {
                GraphUpdateOperation::DeleteInsert { pattern, .. } => {
                    pattern.visit_called_functions(visit);
                }
                GraphUpdateOperation::InsertData { .. }
                | GraphUpdateOperation::DeleteData { .. }
                | GraphUpdateOperation::Load { .. }
                | GraphUpdateOperation::Clear { .. }
                | GraphUpdateOperation::Create { .. }
                | GraphUpdateOperation::Drop { .. } => (),
            }
        }
    }
}

impl GraphPattern {
    /// Visit each function that this pattern calls by its IRI, once for each call.
    pub fn visit_called_functions<'a>(&'a self, visit: Visit<'a, '_>) {
        match self {
            Self::Bgp { .. } | Self::Path { .. } | Self::Values { .. } => (),
            Self::Join { left, right }
            | Self::Union { left, right }
            | Self::Minus { left, right, .. } => {
                left.visit_called_functions(visit);
                right.visit_called_functions(visit);
            }
            #[cfg(feature = "sep-0006")]
            Self::Lateral { left, right } => {
                left.visit_called_functions(visit);
                right.visit_called_functions(visit);
            }
            Self::LeftJoin {
                left,
                right,
                expression,
            } => {
                left.visit_called_functions(visit);
                right.visit_called_functions(visit);
                if let Some(expression) = expression {
                    expression.visit_called_functions(visit);
                }
            }
            Self::Filter { expr, inner } => {
                inner.visit_called_functions(visit);
                expr.visit_called_functions(visit);
            }
            Self::Extend {
                inner, expression, ..
            } => {
                inner.visit_called_functions(visit);
                expression.visit_called_functions(visit);
            }
            Self::OrderBy { inner, expression } => {
                inner.visit_called_functions(visit);
                for order in expression {
                    match order {
                        OrderExpression::Asc(expression) | OrderExpression::Desc(expression) => {
                            expression.visit_called_functions(visit);
                        }
                    }
                }
            }
            Self::Group {
                inner, aggregates, ..
            } => {
                inner.visit_called_functions(visit);
                for (_, aggregate) in aggregates {
                    match aggregate {
                        AggregateExpression::CountSolutions { .. } => (),
                        AggregateExpression::FunctionCall { expr, .. } => {
                            expr.visit_called_functions(visit);
                        }
                    }
                }
            }
            Self::Graph { inner, .. }
            | Self::Project { inner, .. }
            | Self::ProjectWithSourceScope { inner, .. }
            | Self::Distinct { inner }
            | Self::Reduced { inner }
            | Self::Slice { inner, .. }
            | Self::Service { inner, .. } => inner.visit_called_functions(visit),
        }
    }
}

impl Expression {
    /// Visit each function that this expression calls by its IRI, once for each call.
    pub fn visit_called_functions<'a>(&'a self, visit: Visit<'a, '_>) {
        match self {
            Self::NamedNode(_) | Self::Literal(_) | Self::Variable(_) | Self::Bound(_) => (),
            Self::Or(left, right)
            | Self::And(left, right)
            | Self::Equal(left, right)
            | Self::SameTerm(left, right)
            | Self::Greater(left, right)
            | Self::GreaterOrEqual(left, right)
            | Self::Less(left, right)
            | Self::LessOrEqual(left, right)
            | Self::Add(left, right)
            | Self::Subtract(left, right)
            | Self::Multiply(left, right)
            | Self::Divide(left, right) => {
                left.visit_called_functions(visit);
                right.visit_called_functions(visit);
            }
            Self::In(value, list) => {
                value.visit_called_functions(visit);
                visit_all(list, visit);
            }
            Self::UnaryPlus(inner) | Self::UnaryMinus(inner) | Self::Not(inner) => {
                inner.visit_called_functions(visit);
            }
            Self::Exists(pattern) => pattern.visit_called_functions(visit),
            Self::If(condition, then, otherwise) => {
                condition.visit_called_functions(visit);
                then.visit_called_functions(visit);
                otherwise.visit_called_functions(visit);
            }
            Self::Coalesce(list) => visit_all(list, visit),
            Self::FunctionCall(function, arguments) => {
                if let Function::Custom(name) = function {
                    visit(name);
                }
                visit_all(arguments, visit);
            }
        }
    }
}

fn visit_all<'a>(expressions: &'a [Expression], visit: Visit<'a, '_>) {
    for expression in expressions {
        expression.visit_called_functions(visit);
    }
}

#[cfg(test)]
mod tests {
    use crate::SparqlParser;

    fn called(source: &str, is_update: bool) -> Vec<String> {
        let mut names = Vec::new();
        if is_update {
            let update = SparqlParser::new().parse_update(source).unwrap();
            update.visit_called_functions(&mut |name| names.push(name.as_str().to_owned()));
        } else {
            let query = SparqlParser::new().parse_query(source).unwrap();
            query.visit_called_functions(&mut |name| names.push(name.as_str().to_owned()));
        }
        names.sort();
        names
    }

    #[test]
    fn finds_a_call_in_every_place_of_a_query() {
        for query in [
            "SELECT (<urn:f>(1) AS ?t) {}",
            "SELECT * { BIND(<urn:f>() AS ?t) }",
            "SELECT * { ?s ?p ?o FILTER(<urn:f>(?o)) }",
            "SELECT * { ?s ?p ?o FILTER(?o IN (1, <urn:f>(?s))) }",
            "SELECT * { ?s ?p ?o FILTER(-<urn:f>(?o) + 1 < 3 && !BOUND(?s)) }",
            "SELECT * { ?s ?p ?o FILTER(IF(?o, COALESCE(<urn:f>(?o)), STR(?s))) }",
            "SELECT * { ?s ?p ?o FILTER NOT EXISTS { ?s ?q ?r FILTER(<urn:f>(?r)) } }",
            "SELECT * { ?s ?p ?o OPTIONAL { ?s ?q ?r FILTER(<urn:f>(?o)) } }",
            "SELECT * { { ?s ?p ?o } UNION { GRAPH ?g { ?s ?p ?o FILTER(<urn:f>(?o)) } } }",
            "SELECT * { ?s ?p ?o MINUS { SELECT DISTINCT ?s { ?s ?p ?o FILTER(<urn:f>(?o)) } LIMIT 1 } }",
            "SELECT * { ?s ?p ?o } ORDER BY DESC(<urn:f>(?o))",
            "SELECT (SUM(<urn:f>(?o)) AS ?t) { ?s ?p ?o }",
            "SELECT ?s { ?s ?p ?o } GROUP BY ?s HAVING(<urn:f>(COUNT(*)))",
            "ASK { FILTER(<urn:f>(STR(1))) }",
            "CONSTRUCT { ?s ?p ?t } { ?s ?p ?o BIND(<urn:f>(?o) AS ?t) }",
            "DESCRIBE ?s { ?s ?p ?o FILTER(<urn:f>(?o)) }",
        ] {
            assert_eq!(called(query, false), ["urn:f"], "{query}");
        }
    }

    #[test]
    fn finds_nested_calls_and_nothing_else() {
        assert_eq!(
            called("SELECT (<urn:f>(<urn:g>(1)) AS ?t) {}", false),
            ["urn:f", "urn:g"]
        );
        assert!(
            called(
                "SELECT (COUNT(*) AS ?n) { VALUES ?s { <urn:f> } ?s <urn:f>* ?o }",
                false
            )
            .is_empty()
        );
    }

    #[test]
    fn finds_a_call_in_an_update() {
        assert_eq!(
            called(
                "INSERT DATA { <urn:a> <urn:b> <urn:c> } ; CLEAR ALL ; \
                 INSERT { ?s ?p ?t } WHERE { ?s ?p ?o BIND(<urn:f>(?o) AS ?t) }",
                true
            ),
            ["urn:f"]
        );
    }
}
