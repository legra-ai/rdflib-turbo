//! The rows that a nested group of an update has on its own.
//!
//! A lazy join gives the group the values of the outer row everywhere, also in expressions that
//! have no value there by SPARQL. RDFLib only does that in queries. In an update it evaluates the
//! group on its own, as SPARQL does, and leaves out an outer row that fits none of its rows.
use super::*;

/// The values that the shared variables have in the rows of the group. A row need not have a
/// value for all of them, so the values are kept by the columns that they are for.
struct Rows<T> {
    values: FxHashMap<Vec<usize>, FxHashSet<Vec<T>>>,
    /// Whether every outer row fits: one row has none of these variables.
    fit_all: bool,
}

/// Checks outer rows against a group on its own.
///
/// If the group can start with a shared value of the outer row, that finds the rows quickly. If
/// not, it is evaluated once for each named graph, when the first outer row for that graph comes.
pub(super) struct GroupAlone<'a, T> {
    group: InternalTupleEvaluator<'a, T>,
    compared: Rc<[usize]>,
    given: Rc<[usize]>,
    globals: Rc<InternalTuple<T>>,
    active_graph: Option<ActiveGraph<T>>,
    /// The column that names the graph, if the rows show it.
    graph: Option<usize>,
    remembered: RefCell<FxHashMap<Option<T>, Rc<Rows<T>>>>,
    wanted: Option<Rc<Wanted<T>>>,
}

/// The outer row that a group on its own should fit, for the OPTIONALs at the end of the group.
///
/// Such an OPTIONAL first looks with the outer values that its row has no value for. What it finds
/// are its rows that fit. If it finds nothing, one look without those values is enough: if there is
/// a row, all of them have another value, and if there is none, the row before it stays.
/// So it does not have to read all its rows for each outer row.
pub(super) struct Wanted<T> {
    compared: Rc<[usize]>,
    outer: RefCell<Option<Rc<InternalTuple<T>>>>,
}

pub(super) type WantedCell<T> = RefCell<Option<Rc<Wanted<T>>>>;

/// [`Wanted`] for one OPTIONAL, with the columns that its statements give.
pub(super) struct WantedOptional<T> {
    wanted: Rc<Wanted<T>>,
    columns: Rc<[usize]>,
}

pub(super) struct WantedValues<T> {
    outer: Rc<InternalTuple<T>>,
    columns: Rc<[usize]>,
}

impl<T> WantedOptional<T> {
    /// The values for this evaluation, or `None` if it is not the check of an outer row.
    pub(super) fn current(&self) -> Option<WantedValues<T>> {
        Some(WantedValues {
            outer: self.wanted.outer.borrow().clone()?,
            columns: Rc::clone(&self.columns),
        })
    }
}

impl<T: Clone> WantedValues<T> {
    /// Adds the outer values for which this row has none, and returns whether there are any.
    pub(super) fn add_to(&self, row: &mut InternalTuple<T>) -> bool {
        let mut added = false;
        for &column in &*self.columns {
            if !row.contains(column)
                && let Some(value) = self.outer.get(column)
            {
                row.set(column, value.clone());
                added = true;
            }
        }
        added
    }

    /// Whether the OPTIONAL has rows for `left`, of which none fits the outer row.
    /// `left` needs the initial values too: the row of a subquery does not have them.
    pub(super) fn finds_other(
        &self,
        left: &InternalTuple<T>,
        right: &InternalTupleEvaluator<'_, T>,
        expression: &Rc<dyn Fn(&InternalTuple<T>) -> Option<bool> + '_>,
    ) -> bool {
        self.add_to(&mut left.clone())
            && right(left.clone()).any(|row| row.is_ok_and(|row| expression(&row).unwrap_or(false)))
    }
}

/// Whether every row of this pattern has a value for each of its variables.
fn is_statements(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::QuadPattern { .. } => true,
        GraphPattern::Join { left, right, .. } => is_statements(left) && is_statements(right),
        _ => false,
    }
}

impl<T: Clone + Eq + Hash> Rows<T> {
    fn read(
        rows: InternalTuplesIterator<'_, T>,
        compared: &[usize],
        globals: &InternalTuple<T>,
    ) -> Self {
        let mut values = FxHashMap::<_, FxHashSet<_>>::default();
        for row in rows {
            // An error decides nothing: the join itself reports it.
            let columns = match &row {
                Ok(row) if row.contradicts(globals) => continue,
                Ok(row) => compared
                    .iter()
                    .copied()
                    .filter(|column| row.contains(*column))
                    .collect(),
                Err(_) => Vec::new(), // bounded: empty.
            };
            if columns.is_empty() {
                return Self {
                    values: FxHashMap::default(),
                    fit_all: true,
                };
            }
            if let Ok(row) = row {
                let key = columns
                    .iter()
                    .filter_map(|column| row.get(*column).cloned())
                    .collect::<Vec<_>>();
                values.entry(columns).or_default().insert(key);
            }
        }
        Self {
            values,
            fit_all: false,
        }
    }

    fn fit(&self, outer: &InternalTuple<T>) -> bool {
        self.fit_all
            || self.values.iter().any(|(columns, values)| {
                columns
                    .iter()
                    .map(|column| outer.get(*column).cloned())
                    .collect::<Option<Vec<_>>>()
                    .is_none_or(|key| values.contains(&key))
            })
    }
}

impl<T: Clone + Eq + Hash> GroupAlone<'_, T> {
    fn want(&self, outer: Option<InternalTuple<T>>) {
        if let Some(wanted) = &self.wanted {
            *wanted.outer.borrow_mut() = outer.map(Rc::new);
        }
    }

    /// Whether the group has a row on its own that fits this outer row.
    pub(super) fn fits(&self, outer: &InternalTuple<T>) -> bool {
        let mut start = InternalTuple::clone(&self.globals);
        let mut is_given = false;
        let graph = match self
            .graph
            .and_then(|column| Some((column, outer.get(column)?)))
        {
            Some((column, graph)) => {
                start.set(column, graph.clone());
                Some(graph.clone())
            }
            None => self.active_graph.as_ref().and_then(ActiveGraph::get),
        };
        for column in &*self.given {
            if let Some(value) = outer.get(*column) {
                start.set(*column, value.clone());
                is_given = true;
            }
        }
        if is_given {
            self.want(Some(outer.clone()));
            let fits = (self.group)(start).any(|row| {
                // An error decides nothing: the join itself reports it.
                row.map_or(true, |row| {
                    !row.contradicts(&self.globals)
                        && self.compared.iter().all(|column| {
                            let (own, outer) = (row.get(*column), outer.get(*column));
                            own.is_none() || outer.is_none() || own == outer
                        })
                })
            });
            self.want(None);
            return fits;
        }
        let known = self.remembered.borrow().get(&graph).map(Rc::clone);
        let rows = known.unwrap_or_else(|| {
            // All rows are read here, so no OPTIONAL gets an outer value.
            self.want(Some(InternalTuple::with_capacity(0)));
            let rows = Rows::read((self.group)(start), &self.compared, &self.globals);
            self.want(None);
            let rows = Rc::new(rows);
            self.remembered.borrow_mut().insert(graph, Rc::clone(&rows));
            rows
        });
        rows.fit(outer)
    }
}

impl<'a, D: QueryableDataset<'a>> SimpleEvaluator<'a, D> {
    /// The check of outer rows for a join of an update that cannot compare the values itself.
    ///
    /// Not inside OPTIONAL, MINUS and EXISTS: fewer rows there can make the update change more.
    #[inline(never)]
    pub(super) fn group_alone(
        &self,
        group: &InternalTupleEvaluator<'a, D::InternalTerm>,
        join: &LazyJoin,
        wanted: Option<Rc<Wanted<D::InternalTerm>>>,
        globals: &Rc<InternalTuple<D::InternalTerm>>,
        encoded_variables: &mut Vec<Variable>,
    ) -> Option<GroupAlone<'a, D::InternalTerm>> {
        if !self.is_update || self.in_minus.get() || self.outer_row.is_some() {
            return None;
        }
        let given = join.given_variables.as_ref()?;
        let mut columns = |variables: &[Variable]| {
            variables
                .iter()
                .map(|variable| encode_variable(encoded_variables, variable))
                .collect::<Rc<[_]>>() // bounded: the variables of one query.
        };
        Some(GroupAlone {
            group: Rc::clone(group),
            given: columns(given),
            compared: columns(&join.compared_variables),
            globals: Rc::clone(globals),
            active_graph: self.active_graphs.innermost(),
            graph: columns(join.graph.as_slice()).first().copied(),
            remembered: RefCell::default(),
            wanted,
        })
    }

    /// Before the right side of a join is prepared.
    #[inline(never)]
    pub(super) fn enter_wanted(
        &self,
        algorithm: &JoinAlgorithm,
        encoded_variables: &mut Vec<Variable>,
    ) -> Option<Rc<Wanted<D::InternalTerm>>> {
        let JoinAlgorithm::RdfLibLazy(join) = algorithm else {
            return None;
        };
        if self.is_update {
            let compared = join.compared_variables.iter();
            *self.wanted.borrow_mut() = Some(Rc::new(Wanted {
                compared: compared
                    .map(|variable| encode_variable(encoded_variables, variable))
                    .collect(), // bounded: the variables of one query.
                outer: RefCell::default(),
            }));
        }
        self.wanted.borrow().clone()
    }

    /// Only OPTIONAL, FILTER and BIND pass on the rows before them one by one.
    pub(super) fn leave_wanted(&self, pattern: &GraphPattern) {
        if !matches!(
            pattern,
            GraphPattern::LeftJoin { .. }
                | GraphPattern::Filter { .. }
                | GraphPattern::RdfLibFilter { .. }
                | GraphPattern::Extend { .. }
        ) {
            self.wanted.take();
        }
    }

    #[inline(never)]
    pub(super) fn wanted_of_optional(
        &self,
        right: &GraphPattern,
        encoded_variables: &mut Vec<Variable>,
    ) -> Option<WantedOptional<D::InternalTerm>> {
        let wanted = self.wanted.borrow().clone()?;
        let mut columns = Vec::new(); // bounded: the variables of one OPTIONAL.
        if is_statements(right) {
            right.lookup_used_variables(&mut |variable| {
                let column = encode_variable(encoded_variables, variable);
                if wanted.compared.contains(&column)
                    && self.active_graphs.of_variable(variable).is_none()
                {
                    columns.push(column);
                }
            });
        }
        Some(WantedOptional {
            wanted,
            columns: columns.into(),
        })
    }
}
