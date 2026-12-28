//! An exact RDFLib Graph on its own Memory store: one direct context read.
//!
//! `Graph.__iter__` on `Memory` yields a copy of the store's per-context triple
//! set. Reading that set directly yields the same rows without the generator,
//! the per-row context generator and the pattern dispatch. The source is exact
//! only when no user code can run while it is read or later observed: the
//! Graph, its store and every term are the exact RDFLib classes.
use super::source::Row;
use pyo3::exceptions::PyValueError;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PySet, PyString, PyTuple, PyType};
use pyshacl_turbo_engine::oxigraph::model::*;
use std::collections::HashMap;

/// The live store context of one exact ordinary Graph.
pub(super) struct ExactContext<'py> {
    pub store: Bound<'py, PyAny>,
    /// `Memory.__ctx_to_str(graph)`: the context's key in the store.
    pub key: String,
    /// The store's live row set, absent while the context holds no rows.
    pub live: Option<Bound<'py, PySet>>,
    /// The store's subject index, over all its contexts: subjects in the order
    /// they were first added.
    pub subjects: Bound<'py, PyDict>,
}
impl<'py> ExactContext<'py> {
    /// A private copy of the live rows, as `Memory.triples` iterates.
    pub fn rows(&self) -> PyResult<Bound<'py, PySet>> {
        match &self.live {
            // Detached inserts must not observe mutation.
            Some(live) => Ok(live.call_method0("copy")?.cast_into::<PySet>()?),
            None => PySet::empty(self.store.py()),
        }
    }
}

/// The store and context key of an exact Graph on an exact Memory store, or
/// `None` when the source may run user code (a subclass or another store).
pub(super) fn context_key<'py>(
    source: &Bound<'py, PyAny>,
) -> PyResult<Option<(Bound<'py, PyAny>, String)>> {
    let py = source.py();
    if !source
        .get_type()
        .is(&py.import("rdflib.graph")?.getattr("Graph")?)
    {
        return Ok(None);
    }
    let store = source.getattr("store")?;
    if !store.get_type().is(&py
        .import("rdflib.plugins.stores.memory")?
        .getattr("Memory")?)
    {
        return Ok(None);
    }
    // The same key and side effect as Memory.triples(context=graph).
    let key = store
        .call_method1("_Memory__ctx_to_str", (source,))?
        .extract::<String>()?;
    Ok(Some((store, key)))
}

/// The exact store context of one ordinary Graph, or `None` when the source
/// may run user code (subclasses, other stores, foreign term classes).
pub(super) fn exact_context<'py>(
    source: &Bound<'py, PyAny>,
    classes: &[Py<PyType>; 3],
) -> PyResult<Option<ExactContext<'py>>> {
    let py = source.py();
    let term = py.import("rdflib.term")?;
    for (class, name) in classes.iter().zip(["URIRef", "BNode", "Literal"]) {
        if !class.bind(py).is(&term.getattr(name)?) {
            return Ok(None);
        }
    }
    let Some((store, key)) = context_key(source)? else {
        return Ok(None);
    };
    let contexts = store
        .getattr("_Memory__contextTriples")?
        .cast_into::<PyDict>()?;
    let live = contexts
        .get_item(&key)?
        .map(|rows| rows.cast_into::<PySet>())
        .transpose()?;
    let subjects = store.getattr("_Memory__spo")?.cast_into::<PyDict>()?;
    Ok(Some(ExactContext {
        store,
        key,
        live,
        subjects,
    }))
}

/// Exact-term row reader for one copy. Each distinct IRI or blank-node
/// receiver is checked and converted once; literals are converted per row.
pub(super) struct ExactRows<'py> {
    classes: [Bound<'py, PyType>; 3],
    nodes: Bound<'py, PyDict>,
    // bounded: one call's distinct IRI and blank-node receivers, all owned by
    // the copied row set that outlives this reader.
    resources: HashMap<usize, Term>,
    // bounded: one call's distinct datatype receivers, owned by those literals.
    datatypes: HashMap<usize, NamedNode>,
}
impl<'py> ExactRows<'py> {
    pub fn new(py: Python<'py>, classes: &[Py<PyType>; 3], nodes: &Bound<'py, PyDict>) -> Self {
        Self {
            classes: classes.each_ref().map(|class| class.bind(py).clone()),
            nodes: nodes.clone(),
            resources: HashMap::new(),
            datatypes: HashMap::new(),
        }
    }
    /// The staged row, or `None` when a term is not an exact RDFLib instance.
    pub fn row(&mut self, row: &Bound<'py, PyAny>) -> PyResult<Option<Row>> {
        // Memory stores only (s, p, o) tuples in its context sets.
        let row = row.cast::<PyTuple>()?;
        let [s, p, o] = [row.get_item(0)?, row.get_item(1)?, row.get_item(2)?];
        if ![&s, &p, &o]
            .iter()
            .all(|term| self.classes.iter().any(|class| term.get_type().is(class)))
        {
            return Ok(None);
        }
        let subject: NamedOrBlankNode = match self.resource(&s)? {
            Some(Term::NamedNode(n)) => n.into(),
            Some(Term::BlankNode(n)) => n.into(),
            _ => {
                return Err(PyValueError::new_err(
                    "RDF subjects must be IRIs or blank nodes",
                ));
            }
        };
        let Some(Term::NamedNode(predicate)) = self.resource(&p)? else {
            return Err(PyValueError::new_err("RDF predicates must be IRIs"));
        };
        let (object, boolean) = match self.resource(&o)? {
            Some(term) => (term, false),
            None => self.literal(&o)?,
        };
        Ok(Some(Row {
            quad: Quad::new(subject, predicate, object, GraphName::DefaultGraph),
            boolean,
        }))
    }
    /// An exact IRI or blank node, converted once per receiver.
    fn resource(&mut self, term: &Bound<'py, PyAny>) -> PyResult<Option<Term>> {
        let kind = term.get_type();
        let named = kind.is(&self.classes[0]);
        if !named && !kind.is(&self.classes[1]) {
            return Ok(None);
        }
        let identity = term.as_ptr() as usize;
        if let Some(term) = self.resources.get(&identity) {
            return Ok(Some(term.clone()));
        }
        let text = term.cast::<PyString>()?.to_str()?;
        let converted: Term = if named {
            NamedNode::new(text)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
                .into()
        } else {
            self.nodes.set_item(text, term)?;
            BlankNode::new(text)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
                .into()
        };
        self.resources.insert(identity, converted.clone());
        Ok(Some(converted))
    }
}

impl<'py> ExactRows<'py> {
    /// One exact RDFLib Literal, read from its slots as `Factories::stage` reads it.
    fn literal(&mut self, value: &Bound<'py, PyAny>) -> PyResult<(Term, bool)> {
        let text = value.cast::<PyString>()?.to_str()?;
        let language = value.getattr(intern!(value.py(), "_language"))?;
        let datatype = value.getattr(intern!(value.py(), "_datatype"))?;
        let datatype = if datatype.is_none() || !datatype.is_truthy()? {
            None
        } else {
            Some(self.datatype(&datatype)?)
        };
        let observation = matches!(text, "true" | "false")
            && datatype
                .as_ref()
                .is_some_and(|d| d.as_str() == super::source::BOOLEAN)
            && language.is_none();
        let term = if !language.is_none() {
            Literal::new_language_tagged_literal(text, language.extract::<String>()?)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        } else if let Some(datatype) = datatype {
            Literal::new_typed_literal(text, datatype)
        } else {
            Literal::new_simple_literal(text)
        };
        Ok((term.into(), observation))
    }
    /// A datatype IRI, checked once per datatype receiver.
    fn datatype(&mut self, datatype: &Bound<'py, PyAny>) -> PyResult<NamedNode> {
        let identity = datatype.as_ptr() as usize;
        if let Some(iri) = self.datatypes.get(&identity) {
            return Ok(iri.clone());
        }
        let iri = NamedNode::new(datatype.str()?.to_str()?)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        self.datatypes.insert(identity, iri.clone());
        Ok(iri)
    }
}
