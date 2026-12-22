//! Native copies of exact Memory graphs kept between calls (ADR 0091).
//!
//! A copy is reused only while its store context holds the very same row
//! objects it was built from: the same count, and every row identical. The
//! kept row set holds a strong reference to each of those tuples, so no row
//! address can be taken by another object while the copy is kept. Equality is
//! never sufficient, and nothing is inferred from RDFLib's change events.
//!
//! Row tuples and RDFLib terms are immutable. Mutating a term's private
//! attributes (or its `__class__`) in place is unsupported: it is the one
//! change identity cannot see, and it already corrupts RDFLib's own indexes.
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::sync::critical_section::with_critical_section;
use pyo3::types::{PyCFunction, PyDict, PySet, PyTuple, PyWeakrefReference};
use pyshacl_turbo_engine::oxigraph::model::FrozenDataset;
use std::collections::{HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// The most copies kept at once; the least recently used is released first.
pub(super) const CAPACITY: usize = 4;

/// Object addresses are already unique; spread them, do not hash them.
#[derive(Default)]
pub(super) struct AddressHasher(u64);
impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("row identities are hashed as one address")
    }
    fn write_usize(&mut self, address: usize) {
        self.0 = (address as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_right(29);
    }
}
// bounded: one kept copy's row addresses, one per row of a copy that is kept.
pub(super) type Identities = HashSet<usize, BuildHasherDefault<AddressHasher>>;

/// One native copy and the exact rows it was built from.
pub(super) struct KeptCopy {
    /// Strong references to the copied row tuples: their addresses stay theirs.
    _rows: Py<PySet>,
    identities: Identities,
    pub data: Arc<FrozenDataset>,
    pub canonical_booleans: bool,
    /// The call's blank-node map, replayed into each reusing call.
    nodes: Py<PyDict>,
}
impl KeptCopy {
    pub fn new(
        rows: Bound<'_, PySet>,
        identities: Identities,
        data: Arc<FrozenDataset>,
        canonical_booleans: bool,
        nodes: &Bound<'_, PyDict>,
    ) -> PyResult<Self> {
        Ok(Self {
            _rows: rows.unbind(),
            identities,
            data,
            canonical_booleans,
            nodes: nodes.copy()?.unbind(),
        })
    }
    /// Whether `live` holds exactly the kept row objects.
    fn holds(&self, live: &Bound<'_, PySet>) -> bool {
        // No Python code runs here: a free-threaded build locks the set; with
        // the GIL nothing else can run while the addresses are compared.
        with_critical_section(live.as_any(), || {
            live.len() == self.identities.len()
                && live
                    .iter()
                    .all(|row| self.identities.contains(&(row.as_ptr() as usize)))
        })
    }
    /// Replay the kept blank-node owners into this call's map.
    pub fn replay(&self, nodes: &Bound<'_, PyDict>) -> PyResult<()> {
        nodes.update(self.nodes.bind(nodes.py()).as_mapping())
    }
}

/// One store context's kept copy.
struct Kept {
    /// Weak: the copy is released with its store.
    store: Py<PyWeakrefReference>,
    address: usize,
    context: String,
    /// Per-entry lock: verification reads it, a rebuild replaces it.
    copy: Mutex<Arc<KeptCopy>>,
}
impl Kept {
    fn copy(&self) -> Arc<KeptCopy> {
        self.copy.lock().expect("kept copy lock poisoned").clone()
    }
}

#[derive(Default)]
struct Registry {
    // bounded: at most CAPACITY entries, most recently used first.
    entries: Mutex<VecDeque<Arc<Kept>>>,
}
impl Registry {
    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Arc<Kept>>> {
        self.entries.lock().expect("kept copies lock poisoned")
    }
    /// Remove matching entries; their copies drop after the lock is released.
    fn remove(&self, matches: impl Fn(&Kept) -> bool) -> Vec<Arc<Kept>> {
        let mut entries = self.lock();
        let (removed, kept): (Vec<_>, Vec<_>) = entries.drain(..).partition(|kept| matches(kept));
        entries.extend(kept);
        removed
    }
}

/// The process's kept copies of exact Memory graphs, owned by the module.
#[pyclass(frozen, name = "_InputCopies")]
pub(crate) struct InputCopies {
    registry: Arc<Registry>,
    built: AtomicU64,
    reused: AtomicU64,
}
impl InputCopies {
    fn new() -> Self {
        Self {
            registry: Arc::default(),
            built: AtomicU64::new(0),
            reused: AtomicU64::new(0),
        }
    }
    /// The process's one registry, also published as `shacl._INPUT_COPIES`.
    pub(crate) fn installed(py: Python<'_>) -> PyResult<Py<Self>> {
        // One per process by ADR 0091: copies are kept across calls and
        // callers, bounded by CAPACITY, and released with their stores.
        static COPIES: PyOnceLock<Py<InputCopies>> = PyOnceLock::new();
        COPIES
            .get_or_try_init(py, || Py::new(py, Self::new()))
            .map(|copies| copies.clone_ref(py))
    }
    fn find(&self, store: &Bound<'_, PyAny>, context: &str) -> Option<Arc<Kept>> {
        let address = store.as_ptr() as usize;
        let mut entries = self.registry.lock();
        let index = entries
            .iter()
            .position(|kept| kept.address == address && kept.context == context)?;
        let kept = entries.remove(index).expect("found entry");
        entries.push_front(kept.clone());
        Some(kept)
    }
    /// The kept copy of `store`'s `context`, if `live` still holds its rows.
    pub(super) fn reuse(
        &self,
        store: &Bound<'_, PyAny>,
        context: &str,
        live: &Bound<'_, PySet>,
    ) -> Option<Arc<KeptCopy>> {
        let kept = self.find(store, context)?;
        // An address can outlive its store only between death and callback.
        if !kept
            .store
            .bind(store.py())
            .upgrade()
            .is_some_and(|alive| alive.is(store))
        {
            return None;
        }
        let copy = kept.copy();
        if !copy.holds(live) {
            return None;
        }
        self.reused.fetch_add(1, Ordering::Relaxed);
        Some(copy)
    }
    /// Count one full copy; an ineligible copy releases the context's entry.
    pub(super) fn built(&self, store: Option<(&Bound<'_, PyAny>, &str)>) {
        self.built.fetch_add(1, Ordering::Relaxed);
        if let Some((store, context)) = store {
            let address = store.as_ptr() as usize;
            drop(
                self.registry
                    .remove(|kept| kept.address == address && kept.context == context),
            );
        }
    }
    /// Keep `copy` for `store`'s `context`, replacing any earlier copy.
    pub(super) fn keep(
        &self,
        store: &Bound<'_, PyAny>,
        context: &str,
        copy: KeptCopy,
    ) -> PyResult<()> {
        self.built.fetch_add(1, Ordering::Relaxed);
        let copy = Arc::new(copy);
        if let Some(kept) = self.find(store, context)
            && kept
                .store
                .bind(store.py())
                .upgrade()
                .is_some_and(|alive| alive.is(store))
        {
            let previous = std::mem::replace(
                &mut *kept.copy.lock().expect("kept copy lock poisoned"),
                copy,
            );
            drop(previous);
            return Ok(());
        }
        let address = store.as_ptr() as usize;
        drop(
            self.registry
                .remove(|kept| kept.address == address && kept.context == context),
        );
        let registry: Weak<Registry> = Arc::downgrade(&self.registry);
        let released = PyCFunction::new_closure(
            store.py(),
            Some(c"release_kept_copy"),
            None,
            move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
                let weakref = args.get_item(0)?;
                if let Some(registry) = registry.upgrade() {
                    drop(registry.remove(|kept| kept.store.as_ptr() == weakref.as_ptr()));
                }
                PyResult::Ok(())
            },
        )?;
        let kept = Arc::new(Kept {
            store: PyWeakrefReference::new_with(store, released)?.unbind(),
            address,
            context: context.to_owned(),
            copy: Mutex::new(copy),
        });
        let evicted = {
            let mut entries = self.registry.lock();
            entries.push_front(kept);
            let keep = CAPACITY.min(entries.len());
            entries.split_off(keep)
        };
        drop(evicted);
        Ok(())
    }
}

#[pymethods]
impl InputCopies {
    /// Native copies built (not reused) since the process started.
    #[getter(built)]
    fn built_count(&self) -> u64 {
        self.built.load(Ordering::Relaxed)
    }
    /// Native copies reused since the process started.
    #[getter(reused)]
    fn reused_count(&self) -> u64 {
        self.reused.load(Ordering::Relaxed)
    }
    fn __len__(&self) -> usize {
        self.registry.lock().len()
    }
    /// Release every kept copy.
    fn clear(&self) {
        drop(self.registry.remove(|_| true));
    }
    /// Release the copy kept for `graph`; whether one was kept.
    fn release(&self, graph: &Bound<'_, PyAny>) -> PyResult<bool> {
        let Some((store, context)) = super::memory::context_key(graph)? else {
            return Ok(false);
        };
        let address = store.as_ptr() as usize;
        let removed = self
            .registry
            .remove(|kept| kept.address == address && kept.context == context);
        Ok(!removed.is_empty())
    }
}
