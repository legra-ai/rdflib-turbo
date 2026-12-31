//! TURBO-PATCH: a database belongs to the process that opened it.
//!
//! These tests give the database another number, as every forked child has. The tests in
//! `tests/test_forked_process.py` fork.

use super::*;
use tempfile::TempDir;

const KEY: &[u8] = b"key";

fn open(directory: &TempDir) -> (Db, ColumnFamily) {
    let db = Db::open_read_write(directory.path(), vec![], DbOptions::default()).unwrap();
    let cf = db.column_family("default").unwrap();
    (db, cf)
}

/// Gives the database to another process, or back to this one.
fn set_opener(db: &mut Db, opener: Opener) {
    match &mut db.inner {
        DbKind::ReadOnly(db) => Arc::get_mut(db).unwrap().opener = opener,
        DbKind::ReadWrite(db) => Arc::get_mut(db).unwrap().opener = opener,
    }
}

fn another() -> Opener {
    Opener(Opener::this_process().0 + 1)
}

fn refused<T>(result: Result<T, StorageError>) {
    let error = result.err().expect("There was no error").to_string();
    assert!(error.contains("opened by another process"), "{error}");
}

fn reads_are_refused(db: &Db, cf: &ColumnFamily) {
    refused(db.get(cf, KEY).map(|_| ()));
    refused(db.contains_key(cf, KEY));
    let reader = db.snapshot();
    for reader in [&reader, &reader.clone()] {
        refused(reader.get(cf, KEY).map(|_| ()));
        refused(reader.contains_key(cf, KEY));
        refused(reader.len(cf));
        refused(reader.is_empty(cf));
        let mut rows = reader.scan_prefix(cf, KEY);
        assert!(!rows.is_valid());
        rows.next();
        assert!(rows.key().is_none() && rows.value().is_none());
        refused(rows.status());
        assert!(rows.take_error().is_some() && rows.take_error().is_none());
    }
}

#[test]
fn nothing_of_another_process_reaches_the_disk() {
    let directory = TempDir::new().unwrap();
    let target = directory.path().join("copy");
    let (mut db, cf) = open(&directory);
    db.insert(&cf, KEY, b"value").unwrap();
    let files = || std::fs::read_dir(directory.path()).unwrap().count();
    let before = files();
    set_opener(&mut db, another());
    refused(db.insert(&cf, KEY, b"other"));
    refused(db.flush());
    refused(db.compact(&cf));
    refused(db.backup(&target));
    refused(db.new_sst_file().map(|_| ()));
    refused(db.insert_stt_files(&[]));
    refused(db.start_transaction().map(|_| ()));
    refused(db.start_readable_transaction().map(|_| ()));
    reads_are_refused(&db, &cf);
    assert_eq!(files(), before);
    set_opener(&mut db, Opener::this_process());
    assert_eq!(&*db.get(&cf, KEY).unwrap().unwrap(), b"value");
    drop(db);
    let (db, cf) = open(&directory);
    assert_eq!(db.snapshot().len(&cf).unwrap(), 1);
}

#[test]
fn a_read_only_database_belongs_to_its_process_too() {
    let directory = TempDir::new().unwrap();
    drop(open(&directory));
    let mut db = Db::open_read_only(directory.path(), vec![]).unwrap();
    let cf = db.column_family("default").unwrap();
    set_opener(&mut db, another());
    reads_are_refused(&db, &cf);
    refused(db.backup(&directory.path().join("copy")));
    // It isn't closed here, so its memory stays.
    drop(db);
}

#[test]
fn letting_go_in_another_process_does_not_close_the_database() {
    let directory = TempDir::new().unwrap();
    let (mut db, cf) = open(&directory);
    db.insert(&cf, KEY, b"value").unwrap();
    set_opener(&mut db, another());
    drop(db.snapshot());
    drop(db);
    // The lock is still there, so nothing has closed it.
    let error = Db::open_read_write(directory.path(), vec![], DbOptions::default())
        .err()
        .expect("There was no error");
    assert!(error.to_string().contains("lock"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_database_whose_directory_moved_writes_nothing() {
    let above = TempDir::new().unwrap();
    let (path, moved) = (above.path().join("db"), above.path().join("moved"));
    let db = Db::open_read_write(&path, vec![], DbOptions::default()).unwrap();
    let cf = db.column_family("default").unwrap();
    db.insert(&cf, KEY, b"value").unwrap();
    let refused = |result: Result<(), StorageError>| {
        let error = result.expect_err("There was no error").to_string();
        assert!(error.contains("no longer at"), "{error}");
    };
    std::fs::rename(&path, &moved).unwrap();
    for replaced in [false, true] {
        if replaced {
            std::fs::create_dir(&path).unwrap();
        }
        refused(db.insert(&cf, KEY, b"other"));
        refused(db.flush());
        refused(db.compact(&cf));
        refused(db.new_sst_file().map(|_| ()));
        refused(db.insert_stt_files(&[]));
        refused(db.start_transaction().unwrap().commit());
        refused(db.start_readable_transaction().unwrap().commit());
    }
    std::fs::remove_dir_all(&path).unwrap();
    std::fs::rename(&moved, &path).unwrap();
    db.insert(&cf, KEY, b"other").unwrap();
    assert_eq!(&*db.get(&cf, KEY).unwrap().unwrap(), b"other");
}
