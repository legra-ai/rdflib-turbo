//! The evaluation of a `GRAPH ?g` group for one named graph at a time.
//!
//! The graph in use is kept beside the rows, not in them: a row must not show a value
//! for `?g` before the group is complete, or MINUS, DISTINCT and FILTER would see it.
use super::*;

/// The graph that a group is evaluated for.
pub(super) struct ActiveGraph<T>(Rc<RefCell<Option<T>>>);

impl<T> Clone for ActiveGraph<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: Clone> ActiveGraph<T> {
    pub(super) fn get(&self) -> Option<T> {
        self.0.borrow().clone()
    }

    fn set(&self, graph: &T) {
        *self.0.borrow_mut() = Some(graph.clone());
    }
}

/// The groups around the pattern that is being prepared, by their hidden variable.
pub(super) struct ActiveGraphs<T>(Rc<RefCell<Vec<(Variable, ActiveGraph<T>)>>>);

impl<T> Default for ActiveGraphs<T> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<T> Clone for ActiveGraphs<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> ActiveGraphs<T> {
    pub(super) fn find(&self, name: &NamedNodePattern) -> Option<ActiveGraph<T>> {
        let NamedNodePattern::Variable(name) = name else {
            return None;
        };
        self.of_variable(name)
    }

    /// The graph in use, if this is the hidden variable of a group around the pattern.
    pub(super) fn of_variable(&self, name: &Variable) -> Option<ActiveGraph<T>> {
        self.0
            .borrow()
            .iter()
            .find(|(variable, _)| variable == name)
            .map(|(_, graph)| graph.clone())
    }

    /// The graph of the group around the pattern that is being prepared.
    pub(super) fn innermost(&self) -> Option<ActiveGraph<T>> {
        self.0.borrow().last().map(|(_, graph)| graph.clone())
    }

    /// Prepare something while the hidden variable stands for the graph in use.
    pub(super) fn within<R>(
        &self,
        hidden: &Variable,
        prepare: impl FnOnce() -> R,
    ) -> (ActiveGraph<T>, R) {
        let graph = ActiveGraph(Rc::default());
        self.0.borrow_mut().push((hidden.clone(), graph.clone()));
        let result = prepare();
        self.0.borrow_mut().pop();
        (graph, result)
    }
}

/// Evaluate a group for each named graph, or for the one that the row already binds.
///
/// Inside its braces the name has no value of its own (SPARQL 1.1, 18.6), so the group does not
/// see the one of the row, unless `sees_name`. `from_exists` has the name if a subquery in EXISTS
/// uses it without returning it.
pub(super) fn evaluator<'a, D: QueryableDataset<'a>>(
    dataset: EvalDataset<'a, D>,
    group: InternalTupleEvaluator<'a, D::InternalTerm>,
    active: ActiveGraph<D::InternalTerm>,
    name: usize,
    sees_name: bool,
    from_exists: Option<OuterValues<D::InternalTerm>>,
    hidden: Rc<[usize]>,
) -> InternalTupleEvaluator<'a, D::InternalTerm> {
    Rc::new(move |from| {
        let graphs: Box<dyn Iterator<Item = Result<D::InternalTerm, QueryEvaluationError>> + 'a> =
            match (from.get(name).cloned()).or_else(|| from_exists.as_ref()?.value(0)) {
                Some(graph) => match dataset.contains_internal_graph_name(&graph) {
                    Ok(true) => Box::new(once(Ok(graph))),
                    Ok(false) => return Box::new(empty()),
                    Err(error) => return Box::new(once(Err(error))),
                },
                None => dataset.internal_named_graphs(),
            };
        Box::new(PerGraphIterator {
            graphs,
            group: Rc::clone(&group),
            active: active.clone(),
            name,
            outside: (!hidden.is_empty()).then(|| from.clone()),
            from: if sees_name {
                from.without(&hidden)
            } else {
                from.without(&hidden).without(&[name])
            },
            current: None,
        })
    })
}

impl<T: Clone> InternalTuple<T> {
    fn without(self, hidden: &[usize]) -> Self {
        let mut tuple = self;
        for index in hidden {
            if let Some(value) = tuple.inner.get_mut(*index) {
                *value = None;
            }
        }
        tuple
    }
}

struct PerGraphIterator<'a, T> {
    graphs: Box<dyn Iterator<Item = Result<T, QueryEvaluationError>> + 'a>,
    group: InternalTupleEvaluator<'a, T>,
    active: ActiveGraph<T>,
    name: usize,
    from: InternalTuple<T>,
    /// The row of a join, whose values the group does not see.
    outside: Option<InternalTuple<T>>,
    current: Option<(T, InternalTuplesIterator<'a, T>)>,
}

impl<T: Clone + Eq> Iterator for PerGraphIterator<'_, T> {
    type Item = Result<InternalTuple<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((graph, rows)) = &mut self.current {
                // The patterns read the graph when they start, which can be at any row.
                // Another iterator of the same group may have run in between.
                self.active.set(graph);
                for row in rows {
                    let mut row = match row {
                        Ok(row) => row,
                        Err(error) => return Some(Err(error)),
                    };
                    match row.get(self.name) {
                        Some(value) if value != graph => continue,
                        Some(_) => {}
                        None => row.set(self.name, graph.clone()),
                    }
                    let Some(outside) = &self.outside else {
                        return Some(Ok(row));
                    };
                    if let Some(row) = row.combine_with(outside) {
                        return Some(Ok(row));
                    }
                }
                self.current = None;
            }
            let graph = match self.graphs.next()? {
                Ok(graph) => graph,
                Err(error) => return Some(Err(error)),
            };
            self.active.set(&graph);
            let rows = (self.group)(self.from.clone());
            self.current = Some((graph, rows));
        }
    }
}
