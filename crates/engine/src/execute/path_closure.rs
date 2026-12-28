//! `sh:zeroOrMorePath` and `sh:oneOrMorePath` values reused across focus nodes.
//!
//! Within one call, every node a closure visits is interned once, its one-step
//! successors are read from the data once, and its N-Triples rendering, which
//! orders the values, is made once. A focus node's closure is then a walk over
//! interned ids. The memos are bounded by a byte budget; once it is spent they
//! are released and closures stream per focus node again, as before.

use std::collections::HashMap;

use super::*;

/// Most bytes all of a call's closure memos may retain together.
const CLOSURE_BUDGET: usize = 64 << 20;
/// Most step paths a call memoises.
const STEP_LIMIT: usize = 64;
/// Estimated fixed bytes per interned node: map entry, term, slots and marks.
const NODE_BYTES: usize = 128;

#[cfg(test)]
thread_local! {
    /// One-step successor reads from the data.
    pub(super) static STEP_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A node interned by one step path's memo.
type NodeId = u32;

/// The memo of one step path: its nodes, their successors and renderings.
struct StepMemo {
    // bounded: the call's CLOSURE_BUDGET covers every interned node.
    ids: HashMap<Term, NodeId>,
    nodes: Vec<MemoNode>,
    /// Per node: the walk that last found it, and the walk that last expanded it.
    found: Vec<u32>,
    visited: Vec<u32>,
    generation: u32,
}

/// One interned node.
struct MemoNode {
    term: Term,
    rendered: Option<Box<str>>,
    successors: Option<Box<[NodeId]>>,
}

impl MemoNode {
    fn new(term: Term) -> Self {
        Self {
            term,
            rendered: None,
            successors: None,
        }
    }
}

impl StepMemo {
    fn new() -> Self {
        Self {
            ids: HashMap::new(),
            nodes: Vec::new(),
            found: Vec::new(),
            visited: Vec::new(),
            generation: 0,
        }
    }

    /// Intern `term`, adding its estimated bytes to `bytes`.
    fn intern(&mut self, term: &Term, bytes: &mut usize) -> Result<NodeId> {
        if let Some(id) = self.ids.get(term) {
            return Ok(*id);
        }
        let id = NodeId::try_from(self.nodes.len())
            .map_err(|_| Error::Runtime("Path closure memo exceeded its node range".into()))?;
        *bytes += NODE_BYTES + 2 * term_bytes(term);
        self.ids.insert(term.clone(), id);
        self.nodes.push(MemoNode::new(term.clone()));
        self.found.push(0);
        self.visited.push(0);
        Ok(id)
    }

    /// Read `id`'s one-step successors from the data, once per call.
    fn read_successors(
        &mut self,
        step: &Path,
        data: &(impl GraphRead + ?Sized),
        id: NodeId,
        bytes: &mut usize,
    ) -> Result<()> {
        if self.nodes[id as usize].successors.is_some() {
            return Ok(());
        }
        #[cfg(test)]
        STEP_READS.with(|count| count.set(count.get() + 1));
        let found = step.step(data, &self.nodes[id as usize].term)?;
        let mut successors = Vec::with_capacity(found.len());
        for term in &found {
            successors.push(self.intern(term, bytes)?);
        }
        *bytes += successors.len() * std::mem::size_of::<NodeId>();
        self.nodes[id as usize].successors = Some(successors.into_boxed_slice());
        Ok(())
    }

    fn next_generation(&mut self) -> u32 {
        if self.generation == u32::MAX {
            self.found.fill(0);
            self.visited.fill(0);
            self.generation = 0;
        }
        self.generation += 1;
        self.generation
    }

    /// Every node reachable from `focus` in one or more steps, plus `focus`
    /// itself when `reflexive`, in rendered order.
    fn closure(
        &mut self,
        step: &Path,
        data: &(impl GraphRead + ?Sized),
        focus: &Term,
        reflexive: bool,
        bytes: &mut usize,
    ) -> Result<Vec<Term>> {
        let start = self.intern(focus, bytes)?;
        let walk = self.next_generation();
        let mut found = Vec::new();
        if reflexive {
            self.found[start as usize] = walk;
            found.push(start);
        }
        let mut pending = vec![start];
        while let Some(id) = pending.pop() {
            if self.visited[id as usize] == walk {
                continue;
            }
            self.visited[id as usize] = walk;
            self.read_successors(step, data, id, bytes)?;
            let successors = self.nodes[id as usize]
                .successors
                .as_deref()
                .expect("successors were just read");
            for &next in successors {
                if self.found[next as usize] != walk {
                    self.found[next as usize] = walk;
                    found.push(next);
                }
                pending.push(next);
            }
        }
        if found.len() > 1 {
            for &id in &found {
                let node = &mut self.nodes[id as usize];
                if node.rendered.is_none() {
                    let rendered = node.term.to_string().into_boxed_str();
                    *bytes += rendered.len();
                    node.rendered = Some(rendered);
                }
            }
            found.sort_unstable_by(|left, right| {
                self.nodes[*left as usize]
                    .rendered
                    .cmp(&self.nodes[*right as usize].rendered)
            });
        }
        Ok(found
            .into_iter()
            .map(|id| self.nodes[id as usize].term.clone())
            .collect())
    }
}

fn term_bytes(term: &Term) -> usize {
    match term {
        Term::NamedNode(node) => node.as_str().len(),
        Term::BlankNode(node) => node.as_str().len(),
        Term::Literal(literal) => {
            literal.value().len()
                + literal.datatype().as_str().len()
                + literal.language_tag().map_or(0, |tag| tag.text().len())
        }
        Term::Triple(triple) => triple.to_string().len(),
    }
}

/// The closure memos of one call.
pub(super) struct ClosureMemos {
    // bounded: at most STEP_LIMIT step paths within CLOSURE_BUDGET bytes.
    steps: HashMap<Path, StepMemo>,
    bytes: usize,
    budget: usize,
    exhausted: bool,
}

impl ClosureMemos {
    pub(super) fn new() -> Self {
        Self::with_budget(CLOSURE_BUDGET)
    }

    pub(super) fn with_budget(budget: usize) -> Self {
        Self {
            steps: HashMap::new(),
            bytes: 0,
            budget,
            exhausted: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.steps.clear();
        self.bytes = 0;
        self.exhausted = false;
    }

    /// The closure values of `path` at `focus`, or `None` when `path` is not a
    /// closure or the budget is spent and the caller must stream.
    pub(super) fn values(
        &mut self,
        path: &Path,
        data: &(impl GraphRead + ?Sized),
        focus: &Term,
    ) -> Result<Option<Vec<Term>>> {
        let (step, reflexive) = match path {
            Path::ZeroOrMore(step) => (step.as_ref(), true),
            Path::OneOrMore(step) => (step.as_ref(), false),
            _ => return Ok(None),
        };
        if self.exhausted || (!self.steps.contains_key(step) && self.steps.len() >= STEP_LIMIT) {
            return Ok(None);
        }
        let memo = self.steps.entry(step.clone()).or_insert_with(StepMemo::new);
        let values = memo.closure(step, data, focus, reflexive, &mut self.bytes)?;
        if self.bytes > self.budget {
            self.steps.clear();
            self.bytes = 0;
            self.exhausted = true;
        }
        Ok(Some(values))
    }

    #[cfg(test)]
    pub(super) fn exhausted(&self) -> bool {
        self.exhausted
    }
}
