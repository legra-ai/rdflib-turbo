//! Borrowed reads add no allocations: lexical text is never copied.
//!
//! A counting global allocator records only the measuring thread's requests,
//! so the harness and other tests cannot disturb a measurement.
mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use oxigraph::model::Term;
use oxigraph::store::{LexicalQuad, Store};
use store_facade_model::StoreIri;
use support::corpus::Corpus;
use turbo_store::{
    BlankNodeScope, BorrowedTerm, BorrowedTriple, ExactScan, ForkStore, JournaledStaging,
    QuadPattern, StagedJournal, TermBridge,
};

struct Counting;

thread_local! {
    static MEASURING: Cell<bool> = const { Cell::new(false) };
    static REQUESTS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

impl Counting {
    fn record(layout: Layout) {
        let _ = MEASURING.try_with(|measuring| {
            if measuring.get() {
                REQUESTS.with(|requests| requests.set(requests.get() + 1));
                BYTES.with(|bytes| bytes.set(bytes.get() + layout.size()));
            }
        });
    }

    /// Requests and bytes allocated by `work` on this thread.
    fn measure<T>(work: impl FnOnce() -> T) -> (T, usize, usize) {
        REQUESTS.with(|requests| requests.set(0));
        BYTES.with(|bytes| bytes.set(0));
        MEASURING.with(|measuring| measuring.set(true));
        let result = work();
        MEASURING.with(|measuring| measuring.set(false));
        (result, REQUESTS.with(Cell::get), BYTES.with(Cell::get))
    }
}

// SAFETY: every request is forwarded unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::record(layout);
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::record(layout);
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        Self::record(Layout::from_size_align(size, layout.align()).expect("valid layout"));
        // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract.
        unsafe { System.realloc(pointer, layout, size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const ROWS: usize = 2_000;

fn bridge() -> TermBridge {
    TermBridge::new(BlankNodeScope::of_store(
        &StoreIri::try_new("https://example.org/store/allocations").expect("absolute IRI"),
    ))
}

fn filled_store() -> ForkStore {
    let store = ForkStore::new(Store::new().expect("memory store"));
    let mut corpus = Corpus::new(0xa110_c8ed);
    let mut journal = store.begin_journal().expect("writer");
    for _ in 0..ROWS {
        journal.stage_insert(corpus.quad().as_ref());
    }
    drop(journal.commit().expect("committed"));
    store
}

/// Triple-term nodes in a storage term: each needs one structural box.
fn triple_nodes(term: &Term) -> usize {
    match term {
        #[cfg(feature = "rdf-12")]
        Term::Triple(triple) => {
            1 + triple_nodes(&triple.subject.clone().into())
                + triple_nodes(&triple.predicate.clone().into())
                + triple_nodes(&triple.object)
        }
        _ => 0,
    }
}

/// Read every lexical payload of a borrowed model term.
fn touch(term: &BorrowedTerm<'_>) -> usize {
    match term {
        BorrowedTerm::Iri(iri) => iri.as_str().len(),
        BorrowedTerm::BlankNode(blank) => blank.label().len() + blank.scope().as_str().len(),
        BorrowedTerm::Literal(literal) => {
            literal.lexical().len() + literal.metadata().datatype().as_str().len()
        }
        BorrowedTerm::Triple(triple) => {
            touch(triple.subject()) + touch(triple.predicate()) + touch(triple.object())
        }
        BorrowedTerm::Extension(extension) => extension.lexical().len(),
    }
}

#[test]
fn borrowing_a_leased_row_copies_no_lexical_text() {
    let bridge = bridge();
    let store = filled_store();
    let rows: Vec<LexicalQuad> = store // bounded: ROWS test rows
        .scan(QuadPattern::everything())
        .map(|row| row.expect("readable"))
        .collect();
    assert!(rows.len() > ROWS / 2, "the corpus fills the store");
    let mut boxed = 0;
    for row in &rows {
        let stored = bridge
            .storage_quad(&bridge.borrow_lexical_quad(row).expect("model form"))
            .expect("storage form");
        let expected = triple_nodes(&stored.subject)
            + triple_nodes(&stored.predicate)
            + triple_nodes(&stored.object);
        let (read, requests, bytes) = Counting::measure(|| {
            let quad = bridge.borrow_lexical_quad(row).expect("model form");
            let triple = quad.triple();
            black_box(touch(triple.subject()) + touch(triple.predicate()) + touch(triple.object()))
        });
        assert!(read > 0);
        assert_eq!(requests, expected, "only triple-term boxes allocate");
        assert_eq!(
            bytes,
            expected * size_of::<BorrowedTriple<'_>>(),
            "no lexical bytes"
        );
        boxed += expected;
    }
    assert_eq!(
        boxed > 0,
        cfg!(feature = "rdf-12"),
        "triple terms exist only with rdf-12"
    );
}

#[test]
fn borrowing_a_storage_model_quad_copies_no_lexical_text() {
    let bridge = bridge();
    let mut corpus = Corpus::new(0x0b0e_0e0d);
    for _ in 0..ROWS {
        let quad = corpus.quad();
        let expected = triple_nodes(&quad.subject)
            + triple_nodes(&quad.predicate)
            + triple_nodes(&quad.object);
        let ((), requests, bytes) = Counting::measure(|| {
            let model = bridge.borrow_quad(quad.as_ref()).expect("model form");
            black_box(touch(model.triple().object()));
        });
        assert_eq!(requests, expected);
        assert_eq!(bytes, expected * size_of::<BorrowedTriple<'_>>());
    }
}

/// Scanning through the adapter and bridging every row requests exactly what
/// the fork cursor alone requests, plus the triple-term boxes.
#[test]
fn an_adapter_scan_adds_no_allocations_to_the_fork_cursor() {
    let bridge = bridge();
    let store = filled_store();
    let ((), fork, _) = Counting::measure(|| {
        for row in store
            .store()
            .generalized_quads_for_pattern(None, None, None, None)
            .project_quad_lexical()
        {
            black_box(row.expect("readable"));
        }
    });
    let mut boxes = 0;
    for row in store.scan(QuadPattern::everything()) {
        let stored = bridge
            .storage_quad(
                &bridge
                    .borrow_lexical_quad(&row.expect("readable"))
                    .expect("model"),
            )
            .expect("storage");
        boxes += triple_nodes(&stored.subject)
            + triple_nodes(&stored.predicate)
            + triple_nodes(&stored.object);
    }
    let ((), adapter, _) = Counting::measure(|| {
        for row in store.scan(QuadPattern::everything()) {
            let row = row.expect("readable");
            let quad = bridge.borrow_lexical_quad(&row).expect("model form");
            black_box(touch(quad.triple().object()));
        }
    });
    assert_eq!(adapter, fork + boxes);
}
