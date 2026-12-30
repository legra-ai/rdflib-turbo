//! Native SHACL functions and query preparation with per-evaluation registration.

use spareval::ScopedCustomFunction;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::model;
use bigdecimal::BigDecimal;
use oxigraph::model::*;
use oxigraph::sparql::QueryResults;
use spargebra::{Query, SparqlParser};

use crate::graph::*;
use crate::{Error, GraphRead, Result};

#[cfg(test)]
#[path = "functions_tests.rs"]
mod tests;

mod given;
mod query;
pub(crate) use given::{can_bind, parse, project_bindings};
pub(crate) use query::NativeQuery;
#[cfg(test)]
use query::{Checked, NativePrepared};

pub(crate) type FunctionErrors = Arc<Mutex<Option<Error>>>;

pub(crate) struct Parameter {
    pub path: NamedNode,
    pub variable: Variable,
    pub optional: bool,
}

pub(crate) fn read_parameters(
    graph: &(impl GraphRead + ?Sized),
    node: &Term,
) -> Result<Vec<model::Parameter<Term>>> {
    values(graph, node, "parameter")?
        .into_iter()
        .map(|p| {
            let path = crate::structural::named_role(
                one(graph, &p, "path")?
                    .ok_or_else(|| Error::Invalid("SHACL parameter requires sh:path".into()))?,
                "Parameter path",
            )?;
            let mut parameter = model::Parameter::new(p.clone(), path);
            parameter.optional = boolean(graph, &p, "optional")?;
            parameter.order = one(graph, &p, "order")?;
            // Argument constraints are annotations, not executable shapes (ADR 0010).
            // Their original triples remain in the source graph.
            parameter.names = values(graph, &p, "name")?;
            parameter.descriptions = values(graph, &p, "description")?;
            Ok(parameter)
        })
        .collect()
}

pub(crate) fn lower_parameters(
    declarations: Vec<model::Parameter<Term>>,
) -> Result<Vec<Parameter>> {
    let mut parameters = Vec::new();
    for declaration in declarations {
        let path = declaration.path;
        let name = path.as_str().rsplit(['#', '/']).next().unwrap();
        let variable = Variable::new(name).map_err(|e| Error::Invalid(e.to_string()))?;
        let order = declaration
            .order
            .map(|term| match term {
                Term::Literal(l) => l
                    .value()
                    .parse::<BigDecimal>()
                    .map_err(|e| Error::Invalid(e.to_string())),
                _ => Err(Error::Invalid("Parameter order must be numeric".into())),
            })
            .transpose()?;
        parameters.push((
            order,
            Parameter {
                path,
                variable,
                optional: declaration.optional,
            },
        ));
    }
    let ordered = parameters.iter().all(|(o, _)| o.is_some());
    parameters.sort_by(|(a, x), (b, y)| {
        if ordered {
            a.cmp(b)
        } else {
            x.variable.as_str().cmp(y.variable.as_str())
        }
    });
    Ok(parameters.into_iter().map(|(_, p)| p).collect())
}

struct Function {
    /// One query for each number of arguments, from the required ones up. A variable without
    /// an argument is an ordinary one, also in a subquery.
    queries: Vec<NativeQuery>,
    parameters: Vec<Parameter>,
    output: Option<Variable>,
}

/// The functions declared in the shapes graph, those of an extension host, and those that the
/// host program registered. For one name, the first of these is called.
#[derive(Clone, Default)]
pub(crate) struct Functions(
    Arc<HashMap<NamedNode, Function>>,
    Option<HostFunctions>,
    Option<crate::RegisteredFunctions>,
);

/// Functions a host claimed for one evaluation, with each parameter's optional flag.
#[derive(Clone)]
pub(crate) struct HostFunctions {
    host: crate::Extensions,
    claimed: Arc<HashMap<NamedNode, Vec<bool>>>,
    /// Those that SPARQL can call too. A node expression can call all of them.
    in_queries: Arc<[NamedNode]>,
}

/// Keep the first error of a query. After it nothing is called any more.
fn until_error<'a>(
    errors: &FunctionErrors,
    call: impl Fn(&[Term]) -> Result<Option<Term>> + 'a,
) -> ScopedCustomFunction<'a> {
    let errors = Arc::clone(errors);
    Rc::new(move |args: &[Term]| {
        let kept = || errors.lock().expect("function error mutex poisoned");
        if kept().is_some() {
            return None;
        }
        call(args).unwrap_or_else(|error| {
            *kept() = Some(error);
            None
        })
    })
}

impl Functions {
    pub fn compile(
        graph: &(impl GraphRead + ?Sized),
        namespaces: &[(String, String)],
    ) -> Result<Self> {
        let mut functions = HashMap::new();
        for node in subjects(
            graph,
            &iri(RDF, "type"),
            Some(&iri(SH, "SPARQLFunction").into()),
        )? {
            let name = crate::structural::named_role(node.clone(), "SHACL function")?;
            let select = one(graph, &node, "select")?;
            let ask = one(graph, &node, "ask")?;
            let query = match (select, ask) {
                (Some(text @ Term::Literal(_)), None) => {
                    model::SparqlSelectOrAsk::Select(crate::structural::query(graph, &node, text)?)
                }
                (None, Some(text @ Term::Literal(_))) => {
                    model::SparqlSelectOrAsk::Ask(crate::structural::query(graph, &node, text)?)
                }
                _ => {
                    return Err(Error::Invalid(format!(
                        "Function {node} requires exactly one sh:select or sh:ask"
                    )));
                }
            };
            let mut declaration = model::ShaclFunction::new(name, query);
            declaration.parameters = read_parameters(graph, &node)?;
            let name = declaration.id;
            let parameters = lower_parameters(declaration.parameters)?;
            let (query, is_ask) = match declaration.query {
                model::SparqlSelectOrAsk::Select(query) => (query, false),
                model::SparqlSelectOrAsk::Ask(query) => (query, true),
            };
            let Term::Literal(text) = query.text else {
                unreachable!("Function query literal checked by reader")
            };
            let given: Vec<_> = parameters.iter().map(|p| p.variable.clone()).collect();
            let query = parse(
                &format!(
                    "{}\n{}",
                    crate::sparql::prefixes(graph, query.prefixes, namespaces)?,
                    text.value()
                ),
                &given,
            )
            .map_err(|e| Error::Invalid(format!("SPARQL function parse error: {e}")))?;
            let output = match &query {
                Query::Select { pattern, .. } if !is_ask => {
                    let mut first = None;
                    pattern.on_in_scope_variable(|v| {
                        if first.is_none() {
                            first = Some(v.clone());
                        }
                    });
                    Some(first.ok_or_else(|| {
                        Error::Invalid(format!("Function {node} must select a result variable"))
                    })?)
                }
                Query::Ask { .. } if is_ask => None,
                _ => {
                    return Err(Error::Invalid(format!(
                        "Function {node} query kind does not match its SHACL declaration"
                    )));
                }
            };
            let required = parameters.iter().rposition(|p| !p.optional);
            let queries = (required.map_or(0, |last| last + 1)..=parameters.len())
                .map(|count| {
                    let mut query = query.clone();
                    project_bindings(&mut query, &given[..count]);
                    NativeQuery::new(query)
                })
                .collect();
            functions.insert(
                name,
                Function {
                    queries,
                    parameters,
                    output,
                },
            );
        }
        Ok(Self(Arc::new(functions), None, None))
    }

    pub fn contains(&self, name: &NamedNode) -> bool {
        self.0.contains_key(name)
    }

    /// These native functions, plus the candidates `host` claims for this evaluation.
    /// Asks the host once per candidate; without a host nothing is asked. Queries can call only
    /// those in `in_queries`.
    pub fn with_host<'n>(
        &self,
        host: &crate::Extensions,
        candidates: impl IntoIterator<Item = &'n NamedNode>,
        in_queries: &[NamedNode],
    ) -> Result<Self> {
        let mut claimed = HashMap::new();
        for name in candidates {
            if let Some(optionals) = host.function(name)? {
                claimed.insert(name.clone(), optionals);
            }
        }
        let in_queries = in_queries.iter().filter(|name| claimed.contains_key(*name));
        Ok(Self(
            Arc::clone(&self.0),
            Some(HostFunctions {
                host: host.clone(),
                in_queries: in_queries.cloned().collect(),
                claimed: Arc::new(claimed),
            }),
            self.2.clone(),
        ))
    }

    /// These functions, plus those that the host program registered.
    pub fn with_registered(&self, registered: Option<&crate::RegisteredFunctions>) -> Self {
        Self(Arc::clone(&self.0), self.1.clone(), registered.cloned())
    }

    /// The functions that the queries of the declared functions call.
    pub fn visit_called_functions(&self, visit: &mut dyn FnMut(&NamedNode)) {
        for query in self
            .0
            .values()
            .filter_map(|function| function.queries.last())
        {
            query.visit_called_functions(visit);
        }
    }

    /// The optional flags of a host-claimed function, preferred in node expressions.
    pub fn host_function(&self, name: &NamedNode) -> Option<&[bool]> {
        self.1.as_ref()?.claimed.get(name).map(Vec::as_slice)
    }

    /// Call a host-claimed function on the current data.
    pub fn call_host(
        &self,
        name: &NamedNode,
        arguments: &[Option<Term>],
        data: &(impl GraphRead + ?Sized),
    ) -> Result<Option<Term>> {
        let host = &self
            .1
            .as_ref()
            .expect("host function was claimed by a host")
            .host;
        host.call_function(
            &crate::extensions::ExtensionGraphView(data),
            name,
            arguments,
        )
    }

    fn callbacks<'a, G: GraphRead + ?Sized>(
        &self,
        data: &'a G,
        depth: usize,
        errors: FunctionErrors,
    ) -> HashMap<NamedNode, ScopedCustomFunction<'a>> {
        // bounded: one callback for each function that the shapes name or declare.
        let mut callbacks = HashMap::new();
        if let Some(registered) = &self.2 {
            for name in registered.names() {
                let (registered, function) = (registered.clone(), name.clone());
                let call = move |args: &[Term]| registered.call(&function, args);
                callbacks.insert(name.clone(), until_error(&errors, call));
            }
        }
        if let Some(host) = &self.1 {
            for name in host.in_queries.iter() {
                let (host, function) = (host.host.clone(), name.clone());
                let call = move |args: &[Term]| {
                    let arguments: Vec<_> = args.iter().cloned().map(Some).collect();
                    let data = crate::extensions::ExtensionGraphView(data);
                    host.call_function(&data, &function, &arguments)
                };
                callbacks.insert(name.clone(), until_error(&errors, call));
            }
        }
        for name in self.0.keys() {
            let (functions, function) = (self.clone(), name.clone());
            let call = move |args: &[Term]| functions.call_inner(&function, args, data, depth + 1);
            callbacks.insert(name.clone(), until_error(&errors, call));
        }
        callbacks
    }

    pub fn call(
        &self,
        name: &NamedNode,
        args: &[Term],
        data: &(impl GraphRead + ?Sized),
    ) -> Result<Option<Term>> {
        self.call_inner(name, args, data, 0)
    }

    fn call_inner(
        &self,
        name: &NamedNode,
        args: &[Term],
        data: &(impl GraphRead + ?Sized),
        depth: usize,
    ) -> Result<Option<Term>> {
        if depth >= 64 {
            return Err(Error::Runtime(
                "SHACL function recursion limit exceeded".into(),
            ));
        }
        let function = self
            .0
            .get(name)
            .ok_or_else(|| Error::Invalid(format!("Unknown SHACL function {name}")))?;
        if args.len() > function.parameters.len()
            || function
                .parameters
                .iter()
                .skip(args.len())
                .any(|p| !p.optional)
        {
            return Err(Error::Invalid(format!(
                "Wrong argument count for SHACL function {name}"
            )));
        }
        let left_out = function.parameters.len() - args.len();
        let mut prepared = function.queries[function.queries.len() - 1 - left_out].prepare(self);
        prepared.depth = depth;
        let mut query = prepared.on_queryable_dataset(data);
        for (p, arg) in function.parameters.iter().zip(args) {
            query = query.substitute_variable(p.variable.clone(), arg.clone());
        }
        match query.execute()? {
            QueryResults::Boolean(value) => Ok(Some(Literal::from(value).into())),
            QueryResults::Solutions(mut rows) => Ok(rows
                .next()
                .transpose()?
                .and_then(|row| row.get(function.output.as_ref().unwrap()).cloned())),
            _ => Err(Error::Invalid(
                "SHACL function must return SELECT or ASK results".into(),
            )),
        }
    }
}

/// Execute a query with SHACL functions declared in the supplied shapes graph.
pub fn evaluate_query<'a>(
    data: &'a (impl GraphRead + ?Sized),
    shapes: &(impl GraphRead + ?Sized),
    query: &str,
    namespaces: &[(String, String)],
) -> Result<QueryResults<'a>> {
    let functions = Functions::compile(shapes, namespaces)?;
    let parsed = SparqlParser::new()
        .parse_query(query)
        .map_err(|e| Error::Invalid(format!("SPARQL parse error: {e}")))?;
    NativeQuery::new(parsed)
        .prepare(&functions)
        .on_queryable_dataset(data)
        .execute()
}

#[cfg(test)]
#[path = "functions_borrowed_tests.rs"]
mod borrowed_tests;
