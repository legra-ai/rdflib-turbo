use std::collections::{HashMap, HashSet};

use crate::expression::NodeExpression;
use crate::functions::{Functions, NativeQuery};
use bigdecimal::BigDecimal;
use oxigraph::model::*;
use spargebra::{Query, SparqlParser};

use crate::constraints::{self, Constraint};
use crate::declaration::{DeclarationKind, DeclaredIn};
use crate::graph::*;
use crate::model;
use crate::path::Path;
use crate::shape_selection::{self, ShapeReferences};
use crate::{Error, GraphRead, IndexedShapesSource, Result};

#[cfg(test)]
#[path = "compile_tests.rs"]
mod tests;

pub(crate) enum Target {
    Node(Term),
    Class(Term),
    ImplicitClass(Term),
    Subjects(NamedNode),
    Objects(NamedNode),
    Sparql {
        query: Box<NativeQuery>,
        bindings: Vec<(Variable, Term)>,
    },
}

pub(crate) struct Rule {
    pub node: Term,
    /// A rule only an extension host implements (sh:JSRule).
    pub extension: bool,
    pub order: BigDecimal,
    pub deactivated: bool,
    pub conditions: Vec<usize>,
    /// Whether a condition refers to something that is no shape. The rule
    /// cannot be applied then: such a condition would hold for every node.
    pub unknown_condition: bool,
    pub queries: Vec<NativeQuery>,
    pub triple: Option<[NodeExpression; 3]>,
}

pub(crate) struct Shape {
    pub node: Term,
    pub path: Option<Path>,
    pub path_node: Option<Term>,
    pub order: BigDecimal,
    pub deactivated: bool,
    pub targets: Vec<Target>,
    pub constraints: Vec<Constraint>,
    pub properties: Vec<usize>,
    pub conditions: Vec<usize>,
    pub rules: Vec<Rule>,
    pub messages: Vec<Term>,
    pub severity: NamedNode,
    /// `sh:target` declarations an extension host may resolve.
    pub extension_targets: Vec<ExtensionTarget>,
}

/// An `sh:target` declaration that is not a plain SPARQL target.
pub(crate) struct ExtensionTarget {
    pub declaration: Term,
    /// The native SPARQL target-type target, used when no host claims it.
    pub native: Option<usize>,
}

/// Closed DATA representation requirements, established during compilation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadRequirements {
    SelectedFramesOnly,
    Indexed,
}

/// What one program contains and how its shapes execute.
#[derive(Clone, Debug, Default)]
pub struct CompileOptions {
    /// Compile SHACL-AF functions, rules, targets and expressions.
    pub advanced: bool,
    /// Read the lexical booleans `0` and `1` like RDFLib.
    pub numeric_booleans: bool,
    /// Execute SHACL Core 1.2 conditional shapes.
    pub conditional_shapes: bool,
    /// Limit the program to these shapes, as pySHACL's `use_shapes` does: they
    /// and their blank-node shapes are read, and references to any other named
    /// shape are skipped. Empty compiles every shape.
    pub use_shapes: Vec<Term>,
}

/// Immutable compiled shapes and SPARQL queries; safe to share across validations.
pub struct CompiledShapes {
    pub(crate) options: CompileOptions,
    read_requirements: ReadRequirements,
    pub(crate) graph: IndexedShapesSource,
    pub(crate) shapes: Vec<Shape>,
    pub(crate) execution_order: Vec<usize>,
    pub(crate) functions: Functions,
    pub(crate) namespaces: Vec<(String, String)>,
    /// Vocabulary only an extension host executes; validation refuses it without one.
    pub(crate) extension_requirement: Option<String>,
    /// Function names a host may claim: node-expression calls and SHACL-JS or
    /// bare SHACL function declarations.
    pub(crate) extension_functions: Vec<NamedNode>,
    calls_extension_functions: bool,
    /// The declared `sh:JSFunction`s. SPARQL can call them, unlike the other functions of a host.
    pub(crate) javascript_functions: Vec<NamedNode>,
    called_functions: Vec<NamedNode>,
    shapes_with_empty_targets: Vec<Term>,
    ignored_constraints: Vec<IgnoredConstraint>,
    /// Constraints, by shape index, whose only suitable validator is in JavaScript. A host
    /// that runs JavaScript evaluates them; any other processor ignores them.
    pub(crate) javascript_constraints: Vec<(usize, NamedNode)>,
    missing_property_shapes: Vec<MissingPropertyShape>,
}

/// A use of a constraint component that has no suitable validator for that kind of
/// shape. SHACL 1.0, section 6.2.3, says to ignore it, so the report cannot
/// show that the check did not run.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct IgnoredConstraint {
    /// The shape that uses the component.
    pub shape: Term,
    /// The constraint component.
    pub component: NamedNode,
}

/// A value of `sh:property` about which the shapes graph has no statement at
/// all, such as a misspelled name or a term of a vocabulary that is not there.
/// Other shapes can still be used, but validation fails for a node that needs
/// this one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MissingPropertyShape {
    /// The shape that refers to the property shape.
    pub shape: Term,
    /// The name of the property shape that is missing.
    pub property: NamedNode,
}

/// Whether the graph has a statement about the node.
fn is_described(graph: &(impl GraphRead + ?Sized), node: &Term) -> Result<bool> {
    graph
        .matching_quads(Some(node.as_ref()), None, None, None)
        .next()
        .transpose()
        .map(|quad| quad.is_some())
}

fn order(value: Option<Term>, node: &Term) -> Result<BigDecimal> {
    match value {
        None => Ok(BigDecimal::from(0)),
        Some(Term::Literal(v))
            if ["integer", "decimal", "float", "double"]
                .iter()
                .any(|t| v.datatype() == iri(XSD, t).as_ref()) =>
        {
            v.value()
                .parse()
                .map_err(|_| Error::Invalid(format!("Invalid sh:order on {node}")))
        }
        _ => Err(Error::Invalid(format!(
            "sh:order must be numeric on {node}"
        ))),
    }
}

fn query(
    store: &(impl GraphRead + ?Sized),
    declaration: model::SparqlQuery<Term>,
    construct: bool,
    given: &[Variable],
    namespaces: &[(String, String)],
) -> Result<Query> {
    let Term::Literal(text) = declaration.text else {
        return Err(Error::Invalid(
            "SPARQL query must be a string literal".into(),
        ));
    };
    if text.datatype() != iri(XSD, "string").as_ref() {
        return Err(Error::Invalid("SPARQL query must be an xsd:string".into()));
    }
    let text = format!(
        "{}\n{}",
        crate::sparql::prefixes(store, declaration.prefixes, namespaces)?,
        text.value()
    );
    let parsed = if construct {
        // A rule must not assign its focus node.
        SparqlParser::new()
            .with_external_variable(Variable::new_unchecked("this"))
            .parse_query(&text)
    } else {
        crate::functions::parse(&text, given)
    };
    let mut parsed = parsed.map_err(|e| Error::Invalid(format!("SPARQL parse error: {e}")))?;
    if (construct && !matches!(parsed, Query::Construct { .. }))
        || (!construct && !matches!(parsed, Query::Select { .. }))
    {
        return Err(Error::Invalid(format!(
            "SPARQL query must be {}",
            if construct { "CONSTRUCT" } else { "SELECT" }
        )));
    }
    if let Query::Select { pattern, .. } = &parsed {
        let this = Variable::new_unchecked("this");
        let mut has_this = false;
        pattern.on_in_scope_variable(|v| has_this |= *v == this);
        if !has_this {
            return Err(Error::Invalid("SPARQL target must project ?this".into()));
        }
    }
    // The focus node holds in the template and in each subquery.
    if construct {
        crate::functions::project_bindings(&mut parsed, &[Variable::new_unchecked("this")]);
    }
    Ok(parsed)
}

/// Whether the target is a query that returns `?this` and can never give it a
/// value. Such a query is allowed, and has no target nodes (SHACL-AF, section
/// 3.1), so the report cannot show that the shape checks nothing through it.
fn never_finds_a_node(target: &Target) -> bool {
    let Target::Sparql { query, bindings } = target else {
        return false;
    };
    let Query::Select { pattern, .. } = &query.parsed else {
        return false;
    };
    let this = Variable::new_unchecked("this");
    !bindings.iter().any(|(given, _)| *given == this) && !crate::functions::can_bind(pattern, &this)
}

fn lower_target(
    graph: &(impl GraphRead + ?Sized),
    target: model::Target<Term>,
    namespaces: &[(String, String)],
) -> Result<Target> {
    Ok(match target {
        model::Target::Node(node) => Target::Node(
            node.as_constant()
                .cloned()
                .ok_or_else(|| Error::Unsupported("Non-constant node target".into()))?,
        ),
        model::Target::Where(_) => return Err(Error::Unsupported("sh:targetWhere".into())),
        model::Target::Class(class) => Target::Class(class.into()),
        model::Target::ImplicitClass { class, .. } => Target::ImplicitClass(class),
        model::Target::SubjectsOf(predicate) => Target::Subjects(predicate),
        model::Target::ObjectsOf(predicate) => Target::Objects(predicate),
        model::Target::Sparql(target) => Target::Sparql {
            query: Box::new(NativeQuery::new(query(
                graph,
                target.select,
                false,
                &[],
                namespaces,
            )?)),
            bindings: Vec::new(),
        },
        model::Target::Custom(target) => {
            let definition = crate::structural::target_type(graph, &target.target_type)
                .declared_in(DeclarationKind::Constraint)?;
            let mut bindings = Vec::new();
            for parameter in crate::functions::lower_parameters(definition.parameters)? {
                let values = &target
                    .parameters
                    .iter()
                    .find(|p| p.path.as_str() == parameter.path.as_str())
                    .ok_or_else(|| {
                        Error::Invalid(format!("Missing target parameter {}", parameter.path))
                    })?
                    .values;
                if values.len() > 1 || (values.is_empty() && !parameter.optional) {
                    return Err(Error::Invalid(format!(
                        "Target {} requires one value for {}",
                        target.id, parameter.path
                    )));
                }
                if let Some(value) = values.first() {
                    bindings.push((parameter.variable, value.clone()));
                }
            }
            let given: Vec<_> = bindings.iter().map(|(v, _)| v.clone()).collect();
            let mut parsed = query(graph, definition.select, false, &given, namespaces)?;
            crate::functions::project_bindings(&mut parsed, &given);
            Target::Sparql {
                query: Box::new(NativeQuery::new(parsed)),
                bindings,
            }
        }
    })
}

fn lower_rule(
    graph: &(impl GraphRead + ?Sized),
    declaration: model::ShaclRule<Term>,
    indices: &HashMap<Term, usize>,
    namespaces: &[(String, String)],
) -> Result<Rule> {
    let mut queries = Vec::new();
    let mut triple = None;
    for kind in declaration.kinds {
        match kind {
            model::RuleKind::Sparql(body) => {
                queries.push(NativeQuery::new(query(graph, body, true, &[], namespaces)?))
            }
            model::RuleKind::Triple(body) => {
                if triple.is_some() {
                    return Err(Error::Invalid("Multiple TripleRule bodies".into()));
                }
                triple = Some([
                    NodeExpression::lower(body.subject, indices)?,
                    NodeExpression::lower(body.predicate, indices)?,
                    NodeExpression::lower(body.object, indices)?,
                ]);
            }
        }
    }
    let extension =
        objects(graph, &declaration.id, &iri(RDF, "type"))?.contains(&iri(SH, "JSRule").into());
    Ok(Rule {
        extension,
        order: order(declaration.order, &declaration.id)?,
        node: declaration.id,
        deactivated: declaration.deactivated,
        conditions: declaration
            .conditions
            .iter()
            .map(|n| {
                indices
                    .get(n)
                    .copied()
                    .ok_or_else(|| Error::Invalid("Unknown condition shape".into()))
            })
            .collect::<Result<_>>()?,
        unknown_condition: false,
        queries,
        triple,
    })
}

/// The `sh:target` declarations of `shape` that are not plain SPARQL targets.
fn extension_targets(
    store: &(impl GraphRead + ?Sized),
    shape: &Term,
    custom_targets: &HashMap<Term, usize>,
) -> Result<Vec<ExtensionTarget>> {
    let mut targets = Vec::new();
    for declaration in values(store, shape, "target")? {
        // pySHACL treats a declaration with sh:select, or typed sh:SPARQLTarget,
        // as a SPARQL target before consulting any target type.
        let types = objects(store, &declaration, &iri(RDF, "type"))?;
        if types.contains(&iri(SH, "SPARQLTarget").into())
            || one(store, &declaration, "select")?.is_some()
        {
            continue;
        }
        targets.push(ExtensionTarget {
            native: custom_targets.get(&declaration).copied(),
            declaration,
        });
    }
    Ok(targets)
}

/// Function names a host may claim, in a stable order, and whether a node expression calls one.
fn extension_functions(
    store: &(impl GraphRead + ?Sized),
    shapes: &[Shape],
) -> Result<(Vec<NamedNode>, bool)> {
    let mut names = std::collections::BTreeSet::new();
    let mut add = |name: &NamedNode| {
        names.insert(name.clone());
    };
    for shape in shapes {
        for constraint in &shape.constraints {
            if let Constraint::NodeExpression { expression, .. } = constraint {
                expression.visit_functions(&mut add);
            }
        }
        for rule in &shape.rules {
            for expression in rule.triple.iter().flatten() {
                expression.visit_functions(&mut add);
            }
        }
    }
    let called = !names.is_empty();
    for kind in ["JSFunction", "SHACLFunction"] {
        names.extend(declared_functions(store, kind)?);
    }
    Ok((names.into_iter().collect(), called))
}

/// The functions that the shapes graph declares with this SHACL class.
fn declared_functions(store: &(impl GraphRead + ?Sized), kind: &str) -> Result<Vec<NamedNode>> {
    let nodes = subjects(store, &iri(RDF, "type"), Some(&iri(SH, kind).into()))?;
    Ok(nodes
        .into_iter()
        .filter_map(|node| match node {
            Term::NamedNode(node) => Some(node),
            _ => None,
        })
        .collect())
}

/// The functions that the SPARQL of the shapes calls by their IRI and that the shapes graph does
/// not declare as a query. Only the host program can have them.
fn called_functions(shapes: &[Shape], functions: &Functions) -> Vec<NamedNode> {
    // bounded: the distinct names in the text of the shapes.
    let mut names = std::collections::BTreeSet::new();
    let mut keep = |name: &NamedNode| {
        if !functions.contains(name) {
            names.insert(name.clone());
        }
    };
    functions.visit_called_functions(&mut keep);
    for shape in shapes {
        for target in &shape.targets {
            if let Target::Sparql { query, .. } = target {
                query.visit_called_functions(&mut keep);
            }
        }
        for constraint in &shape.constraints {
            if let Constraint::Sparql(constraint) = constraint {
                constraint.query.visit_called_functions(&mut keep);
            }
        }
        for query in shape.rules.iter().flat_map(|rule| &rule.queries) {
            query.visit_called_functions(&mut keep);
        }
    }
    names.into_iter().collect()
}

/// Every shape of the graph: by type, target, rule or incoming shape reference.
pub(crate) fn shape_nodes(
    store: &(impl GraphRead + ?Sized),
    advanced: bool,
    conditional_shapes: bool,
) -> Result<HashSet<Term>> {
    let mut nodes = HashSet::new();
    for kind in ["NodeShape", "PropertyShape"] {
        nodes.extend(subjects(
            store,
            &iri(RDF, "type"),
            Some(&iri(SH, kind).into()),
        )?);
    }
    for name in [
        "targetNode",
        "targetClass",
        "targetSubjectsOf",
        "targetObjectsOf",
    ] {
        nodes.extend(subjects(store, &iri(SH, name), None)?);
    }
    if advanced {
        nodes.extend(subjects(store, &iri(SH, "rule"), None)?);
    }
    let mut parameters = instances(store, &iri(SH, "Parameter").into())?;
    parameters.extend(
        store
            .matching_quads(
                None,
                Some(iri(SH, "parameter").as_ref().into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .map(|q| q.map(|q| q.object))
            .collect::<Result<Vec<_>>>()?,
    );
    for name in ["property", "node"] {
        // Parameter declarations can describe their argument with sh:node
        // or sh:property. This metadata is not a validation entry point.
        // An explicit shape type, target or shape reference still gives a
        // parameter a second, executable role.
        nodes.extend(
            subjects(store, &iri(SH, name), None)?
                .into_iter()
                .filter(|n| !parameters.contains(n)),
        );
    }
    nodes.extend(constraints::shape_references(
        store,
        advanced,
        conditional_shapes,
    )?);
    if advanced {
        for quad in store.matching_quads(
            None,
            Some(iri(SH, "filterShape").as_ref().into()),
            None,
            Some(GraphNameRef::DefaultGraph),
        ) {
            nodes.insert(quad?.object);
        }
    }
    Ok(nodes)
}

impl CompiledShapes {
    /// Whether validation of this program needs an extension host: it uses
    /// SHACL-JS, a bare SHACL function, an unresolved function or target type.
    /// JavaScript that is only declared, as in DASH, is no use of it.
    pub fn uses_extensions(&self) -> bool {
        self.extension_requirement.is_some()
            || self.calls_extension_functions
            || self
                .shapes
                .iter()
                .any(|shape| shape.extension_targets.iter().any(|t| t.native.is_none()))
    }

    /// The functions that the SPARQL of these shapes calls and that the shapes graph does not
    /// declare as a query, each once. A host program that registered some of them passes them
    /// as [`Options::registered`](crate::Options::registered).
    pub fn called_functions(&self) -> &[NamedNode] {
        &self.called_functions
    }

    /// Whether the shapes graph declares this function in JavaScript, for an extension host.
    pub fn declares_in_javascript(&self, function: &NamedNode) -> bool {
        self.javascript_functions.contains(function)
    }

    /// Whether this program can execute against selected ordinary Graph frames.
    /// Unsupported programs retain their established indexed input representation.
    pub fn uses_selected_frames_only(&self) -> bool {
        self.read_requirements == ReadRequirements::SelectedFramesOnly
    }

    /// The shape of each target query that can never give `?this` a value.
    pub fn shapes_with_empty_targets(&self) -> &[Term] {
        &self.shapes_with_empty_targets
    }

    /// Constraints that validation ignores, each shape and component once.
    pub fn ignored_constraints(&self) -> &[IgnoredConstraint] {
        &self.ignored_constraints
    }

    /// Property shapes that a shape refers to, and that the shapes graph does
    /// not describe. Validation fails for a node that needs one of them.
    pub fn missing_property_shapes(&self) -> &[MissingPropertyShape] {
        &self.missing_property_shapes
    }

    /// Shape identities discovered by the shared structural compiler.
    pub fn shape_nodes(&self) -> impl Iterator<Item = &Term> {
        self.shapes.iter().map(|shape| &shape.node)
    }

    pub fn compile(store: IndexedShapesSource, advanced: bool) -> Result<Self> {
        Self::compile_with_boolean_policy(store, advanced, true)
    }

    /// Compile Core 1.2 conditional-shape execution explicitly.
    /// The ordinary compiler retains the pySHACL annotation behavior.
    pub fn compile_conditional_shapes(source: IndexedShapesSource, advanced: bool) -> Result<Self> {
        Self::compile_options(
            source,
            CompileOptions {
                advanced,
                numeric_booleans: true,
                conditional_shapes: true,
                use_shapes: Vec::new(),
            },
        )
    }

    /// Compile explicit options with the built-in decimal and regex policies.
    pub fn compile_options(source: IndexedShapesSource, options: CompileOptions) -> Result<Self> {
        Self::compile_with_regex_policy(source, options, &[], constraints::decimal_digit, None)
    }

    pub fn compile_with_boolean_policy(
        store: IndexedShapesSource,
        advanced: bool,
        numeric_booleans: bool,
    ) -> Result<Self> {
        Self::compile_with_namespaces(store, advanced, numeric_booleans, &[])
    }

    pub fn compile_with_namespaces(
        source: IndexedShapesSource,
        advanced: bool,
        numeric_booleans: bool,
        namespaces: &[(String, String)],
    ) -> Result<Self> {
        Self::compile_with_decimal_policy(
            source,
            advanced,
            numeric_booleans,
            namespaces,
            constraints::decimal_digit,
        )
    }

    /// Compile with the caller's immutable Unicode decimal scalar table.
    ///
    /// ASCII digits use the built-in fast path. A caller's `None` for every
    /// other scalar is authoritative; no alternate Unicode table is consulted.
    pub fn compile_with_decimal_policy(
        source: IndexedShapesSource,
        advanced: bool,
        numeric_booleans: bool,
        namespaces: &[(String, String)],
        non_ascii_decimal: fn(char) -> Option<u8>,
    ) -> Result<Self> {
        Self::compile_with_regex_policy(
            source,
            CompileOptions {
                advanced,
                numeric_booleans,
                ..CompileOptions::default()
            },
            namespaces,
            non_ascii_decimal,
            None,
        )
    }

    /// Compile using explicit host scalar and lexical regex authorities.
    /// The lexical resolver is borrowed during compilation only; matching
    /// retains immutable native tables and never invokes the host interpreter.
    pub fn compile_with_host_policy(
        source: IndexedShapesSource,
        advanced: bool,
        numeric_booleans: bool,
        namespaces: &[(String, String)],
        non_ascii_decimal: fn(char) -> Option<u8>,
        policy: std::sync::Arc<crate::RegexPolicy>,
        lexical: &dyn crate::RegexLexicalResolver,
    ) -> Result<Self> {
        Self::compile_options_with_host_policy(
            source,
            CompileOptions {
                advanced,
                numeric_booleans,
                ..CompileOptions::default()
            },
            namespaces,
            non_ascii_decimal,
            policy,
            lexical,
        )
    }

    /// Compile explicit options using the caller's scalar and regex authorities.
    pub fn compile_options_with_host_policy(
        source: IndexedShapesSource,
        options: CompileOptions,
        namespaces: &[(String, String)],
        non_ascii_decimal: fn(char) -> Option<u8>,
        policy: std::sync::Arc<crate::RegexPolicy>,
        lexical: &dyn crate::RegexLexicalResolver,
    ) -> Result<Self> {
        Self::compile_with_regex_policy(
            source,
            options,
            namespaces,
            non_ascii_decimal,
            Some((policy, lexical)),
        )
    }

    /// Compile only `use_shapes` from this program's retained shapes source.
    pub fn select(
        &self,
        use_shapes: Vec<Term>,
        non_ascii_decimal: fn(char) -> Option<u8>,
        policy: std::sync::Arc<crate::RegexPolicy>,
        lexical: &dyn crate::RegexLexicalResolver,
    ) -> Result<Self> {
        Self::compile_options_with_host_policy(
            self.graph.clone(),
            CompileOptions {
                use_shapes,
                ..self.options.clone()
            },
            &self.namespaces,
            non_ascii_decimal,
            policy,
            lexical,
        )
    }

    fn compile_with_regex_policy(
        source: IndexedShapesSource,
        options: CompileOptions,
        namespaces: &[(String, String)],
        non_ascii_decimal: fn(char) -> Option<u8>,
        regex: Option<(
            std::sync::Arc<crate::RegexPolicy>,
            &dyn crate::RegexLexicalResolver,
        )>,
    ) -> Result<Self> {
        // Declarations with a more specific kind already have it.
        Self::read_program(source, options, namespaces, non_ascii_decimal, regex)
            .declared_in(DeclarationKind::Shape)
    }

    fn read_program(
        source: IndexedShapesSource,
        options: CompileOptions,
        namespaces: &[(String, String)],
        non_ascii_decimal: fn(char) -> Option<u8>,
        regex: Option<(
            std::sync::Arc<crate::RegexPolicy>,
            &dyn crate::RegexLexicalResolver,
        )>,
    ) -> Result<Self> {
        let CompileOptions {
            advanced,
            numeric_booleans,
            conditional_shapes,
            ..
        } = options;
        let digits = constraints::DecimalDigitPolicy::new(non_ascii_decimal);
        let store = crate::shapes_policy::ShapesPolicy::new(&source, numeric_booleans);
        let components = crate::components::Component::discover(&store)
            .declared_in(DeclarationKind::Constraint)?;
        let functions = if advanced {
            Functions::compile(&store, namespaces).declared_in(DeclarationKind::Constraint)?
        } else {
            Functions::default()
        };
        let mut nodes = if options.use_shapes.is_empty() {
            shape_nodes(&store, advanced, conditional_shapes)?
        } else {
            shape_selection::discover(&store, &options.use_shapes, advanced)?
        };
        let mut conditions = if conditional_shapes {
            loop {
                let conditions = crate::conditional_shapes::discover(&store, &mut nodes)?;
                let discovered = nodes.len();
                if !options.use_shapes.is_empty() {
                    shape_selection::add_contained(&store, &mut nodes)?;
                }
                if nodes.len() == discovered {
                    break conditions;
                }
            }
        } else {
            HashMap::new()
        };
        // sh:path can annotate parameter or expression metadata. Decode a
        // property path only when its subject has an executable shape role.
        let mut paths = HashMap::new();
        for shape in &nodes {
            for node in values(&store, shape, "path")? {
                if let std::collections::hash_map::Entry::Vacant(entry) = paths.entry(node.clone())
                {
                    entry.insert(Path::read(&store, &node).declared_in(DeclarationKind::General)?);
                }
            }
        }
        let mut extension_requirement =
            crate::vocabulary::extension_requirement(&store, &components, advanced)?;
        let mut nodes: Vec<_> = nodes.into_iter().collect();
        nodes.sort_by_key(ToString::to_string);
        let references = ShapeReferences::new(&nodes, &options.use_shapes);
        let indices = references.indices();
        let mut shapes = Vec::new();
        let mut shapes_with_empty_targets = Vec::new();
        let mut ignored_constraints = Vec::new();
        let mut javascript_constraints = Vec::new();
        for node in nodes {
            let declaration = crate::structural::read_shape(
                &store,
                &node,
                &paths,
                advanced,
                &functions,
                &components,
                digits,
            )?;
            let (declaration, path, path_node) = match declaration {
                crate::structural::ShapeDeclaration::Node(shape) => (*shape, None, None),
                crate::structural::ShapeDeclaration::Property(shape) => (
                    model::NodeShape {
                        id: shape.id,
                        annotations: shape.annotations,
                        targets: shape.targets,
                        components: shape.components,
                        property_shapes: shape.property_shapes,
                        conditions: shape.conditions,
                        deactivated: shape.deactivated,
                        severity: shape.severity,
                        messages: shape.messages,
                        rules: shape.rules,
                        order: shape.order,
                    },
                    Some(Path::from(shape.path)),
                    shape.path_node,
                ),
            };
            // ADR 0078 remains the default; conditional execution is selected
            // explicitly and does not change rule-condition compilation.
            let deactivated = crate::structural::lower_deactivation(declaration.deactivated)?;
            let mut custom_targets = HashMap::new();
            let targets = declaration
                .targets
                .into_iter()
                .enumerate()
                .map(|(index, target)| {
                    if let model::Target::Custom(custom) = &target {
                        custom_targets.insert(custom.id.clone(), index);
                    }
                    lower_target(&store, target, namespaces)
                })
                .collect::<Result<Vec<_>>>()?;
            if !deactivated {
                let empty = targets.iter().filter(|target| never_finds_a_node(target));
                shapes_with_empty_targets.extend(empty.map(|_| declaration.id.clone()));
            }
            let extension_targets = if advanced {
                extension_targets(&store, &declaration.id, &custom_targets)?
            } else {
                Vec::new()
            };
            if extension_requirement.is_none()
                && !deactivated
                && !values(&store, &declaration.id, "js")?.is_empty()
            {
                extension_requirement = Some(format!("sh:js on {}", declaration.id));
            }
            let mut constraints = Vec::new();
            for component in declaration.components {
                match component {
                    model::Component::Sparql(sparql) => {
                        constraints.push(Constraint::Sparql(Box::new(
                            crate::sparql::lower(&store, *sparql, path.as_ref(), namespaces)
                                .declared_in(DeclarationKind::Constraint)?,
                        )))
                    }
                    model::Component::Expression(expression) => {
                        constraints.push(Constraint::NodeExpression {
                            node: expression
                                .expression
                                .source()
                                .or_else(|| expression.expression.as_constant())
                                .cloned()
                                .ok_or_else(|| {
                                    Error::Invalid("Expression has no source identity".into())
                                })?,
                            expression: NodeExpression::lower(expression.expression, indices)?,
                            messages: expression.messages,
                        })
                    }
                    model::Component::Custom(application) => {
                        let definition = components
                            .iter()
                            .find(|c| c.node.as_str() == application.component.as_str())
                            .ok_or_else(|| {
                                Error::Invalid(format!(
                                    "Unknown constraint component {}",
                                    application.component
                                ))
                            })?;
                        let needs_javascript = definition.needs_javascript(path.is_some());
                        if (definition.host_evaluated || needs_javascript)
                            && !deactivated
                            && extension_requirement.is_none()
                        {
                            extension_requirement =
                                Some(format!("No applicable validator for {}", definition.node));
                        }
                        match definition
                            .lower(&store, application, path.as_ref(), namespaces)
                            .declared_in(DeclarationKind::Constraint)?
                        {
                            Some(lowered) => constraints.extend(lowered),
                            None if deactivated => (),
                            None if needs_javascript => {
                                javascript_constraints.push((shapes.len(), definition.node.clone()))
                            }
                            None => ignored_constraints.push(IgnoredConstraint {
                                shape: declaration.id.clone(),
                                component: definition.node.clone(),
                            }),
                        }
                    }
                    core => {
                        if let Some(constraint) = constraints::lower_one(
                            &store,
                            &declaration.id,
                            path.is_some(),
                            &references,
                            core,
                            digits,
                            regex.as_ref().map(|(policy, lexical)| (policy, *lexical)),
                        )
                        .declared_in(DeclarationKind::Constraint)?
                        {
                            constraints.push(constraint);
                        }
                    }
                }
            }
            let mut properties = Vec::with_capacity(declaration.property_shapes.len());
            for property in &declaration.property_shapes {
                properties.extend(references.resolve(property)?);
            }
            let mut rules = declaration
                .rules
                .into_iter()
                .map(|rule| lower_rule(&store, rule, indices, namespaces))
                .collect::<Result<Vec<_>>>()
                .declared_in(DeclarationKind::Rule)?;
            rules.sort_by(|a, b| {
                a.order
                    .cmp(&b.order)
                    .then_with(|| a.node.to_string().cmp(&b.node.to_string()))
            });
            shapes.push(Shape {
                conditions: if conditional_shapes {
                    conditions
                        .remove(&node)
                        .expect("discovered conditional shape")
                        .iter()
                        .map(|reference| indices[reference])
                        .collect()
                } else {
                    Vec::new()
                },
                order: order(declaration.order, &declaration.id)?,
                deactivated,
                node: declaration.id,
                path,
                path_node,
                targets,
                constraints,
                properties,
                rules,
                messages: declaration.messages,
                severity: NamedNode::new_unchecked(declaration.severity.as_iri()),
                extension_targets,
            });
        }
        // Only the advanced features have rules and node expressions.
        if advanced {
            crate::known_shapes::mark_unknown_shapes(&store, &mut shapes, &components)?;
        }
        let mut missing_property_shapes = Vec::new();
        for shape in &shapes {
            for constraint in &shape.constraints {
                if let Constraint::MemberShape(target) = constraint
                    && shapes[*target].path.is_some()
                {
                    return Err(Error::Invalid(
                        "sh:memberShape requires a node shape".into(),
                    ));
                }
            }
            for &p in &shape.properties {
                let property = &shapes[p];
                if property.path.is_some() {
                    continue;
                }
                match &property.node {
                    Term::NamedNode(name) if !is_described(&store, &property.node)? => {
                        if !shape.deactivated {
                            missing_property_shapes.push(MissingPropertyShape {
                                shape: shape.node.clone(),
                                property: name.clone(),
                            });
                        }
                    }
                    node => {
                        return Err(Error::Malformed {
                            kind: DeclarationKind::General,
                            message: format!("sh:property points to {node} without sh:path"),
                        });
                    }
                }
            }
        }
        let mut execution_order: Vec<_> = (0..shapes.len()).collect();
        execution_order.sort_by(|&a, &b| shapes[a].order.cmp(&shapes[b].order));
        let selected_frames = !advanced
            && missing_property_shapes.is_empty()
            && shapes.iter().all(|shape| {
                shape.rules.is_empty()
                    && shape.conditions.is_empty()
                    && (shape.path.is_none() || shape.properties.is_empty())
                    && shape
                        .constraints
                        .iter()
                        .all(|c| matches!(c, Constraint::Count { .. }))
                    && shape.path.as_ref().is_none_or(|path| {
                        matches!(path, Path::Predicate(_))
                            || crate::SelectedPathRef::predicate_sequence(path).is_some()
                    })
                    && shape.targets.iter().all(|target| {
                        matches!(
                            target,
                            Target::Node(Term::NamedNode(_) | Term::BlankNode(_))
                                | Target::Subjects(_)
                                | Target::Class(_)
                                | Target::ImplicitClass(_)
                        )
                    })
            });
        let (extension_functions, calls_extension_functions) = if advanced {
            extension_functions(&store, &shapes)?
        } else {
            (Vec::new(), false)
        };
        let javascript_functions = if advanced {
            declared_functions(&store, "JSFunction")?
        } else {
            Vec::new()
        };
        Ok(Self {
            shapes_with_empty_targets,
            extension_requirement,
            extension_functions,
            calls_extension_functions,
            javascript_functions,
            called_functions: called_functions(&shapes, &functions),
            ignored_constraints,
            javascript_constraints,
            missing_property_shapes,
            options,
            read_requirements: if selected_frames {
                ReadRequirements::SelectedFramesOnly
            } else {
                ReadRequirements::Indexed
            },
            graph: source,
            shapes,
            execution_order,
            functions,
            namespaces: namespaces.to_vec(),
        })
    }
}
