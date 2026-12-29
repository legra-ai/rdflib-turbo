use super::*;

fn evaluated(
    memory: &Rc<RememberedRows<u32>>,
    key: u32,
    calls: &Cell<usize>,
    rows: u32,
) -> Vec<Result<Row<u32>, QueryEvaluationError>> {
    memory
        .rows(
            vec![Some(key)],
            |key| {
                calls.set(calls.get() + 1);
                Box::new((0..rows).map(move |row| Ok(vec![key[0], Some(row)])))
            },
            |_| 0,
        )
        .collect()
}

#[test]
fn a_key_that_comes_again_is_not_evaluated_again() {
    let calls = Cell::new(0);
    let memory = Rc::new(RememberedRows::new(Rc::default()));
    for key in [1, 2, 1, 2, 1] {
        assert_eq!(evaluated(&memory, key, &calls, 3).len(), 3);
    }
    // No rows is an answer too, and another one than for another key.
    for _ in 0..3 {
        assert!(evaluated(&memory, 3, &calls, 0).is_empty());
    }
    assert_eq!(calls.get(), 3);
}

#[test]
fn only_complete_rows_are_remembered() {
    let memory = Rc::new(RememberedRows::<u32>::new(Rc::default()));
    let rows = |fails: bool| -> Rows<'static, u32> {
        let last = if fails {
            Err(QueryEvaluationError::Cancelled)
        } else {
            Ok(vec![Some(2)])
        };
        Box::new([Ok(vec![Some(1)]), last].into_iter())
    };
    // ASK or LIMIT stops after the first row.
    assert!(
        memory
            .rows(vec![None], |_| rows(false), |_| 0)
            .next()
            .is_some()
    );
    assert_eq!(memory.rows(vec![None], |_| rows(true), |_| 0).count(), 2);
    let again = memory.rows(vec![None], |_| rows(false), |_| 0);
    assert_eq!(again.filter_map(Result::ok).count(), 2);
    let known = memory.rows(vec![None], |_| panic!("the rows are known"), |_| 0);
    assert_eq!(known.filter_map(Result::ok).count(), 2);
}

#[test]
fn the_limit_holds_for_all_subqueries_together_and_gives_no_error() {
    // Room for two keys with one row each.
    let budget = Rc::new(Budget::new(4, 1 << 20));
    let memories = [(); 2].map(|()| Rc::new(RememberedRows::new(Rc::clone(&budget))));
    let calls = Cell::new(0);
    for _ in 0..2 {
        for memory in &memories {
            for key in 0..3 {
                assert_eq!(evaluated(memory, key, &calls, 1).len(), 1);
            }
        }
    }
    assert_eq!(calls.get(), 12 - 2);
    drop(memories);
    assert_eq!(budget.rows.get(), 4);
}

#[test]
fn long_texts_count() {
    let memory = Rc::new(RememberedRows::<u32>::new(Rc::new(Budget::new(100, 1000))));
    let calls = Cell::new(0);
    for _ in 0..2 {
        let rows = memory.rows(
            vec![Some(1)],
            |_| {
                calls.set(calls.get() + 1);
                Box::new(std::iter::once(Ok(vec![Some(1)])))
            },
            |_| 2000,
        );
        assert_eq!(rows.count(), 1);
    }
    assert_eq!(calls.get(), 2);
}

#[test]
fn keys_that_never_repeat_are_forgotten() {
    let budget = Rc::new(Budget::default());
    let rows = budget.rows.get();
    let memory = Rc::new(RememberedRows::new(Rc::clone(&budget)));
    let calls = Cell::new(0);
    for key in 0..5000 {
        evaluated(&memory, key, &calls, 1);
    }
    assert_eq!(budget.rows.get(), rows);
    assert!(memory.by_key.borrow().is_empty());
}
