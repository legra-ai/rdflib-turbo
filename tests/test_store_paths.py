"""One directory has one open store, however its path is written."""

import os
import re
from pathlib import Path

import pytest
from rdflib_turbo import Store


def insert(store, number):
    store.update(f"INSERT DATA {{ <urn:s> <urn:p> {number} }}")


def numbers(store):
    return sorted(int(row[0]) for row in store.query("SELECT ?o { ?s ?p ?o }"))


@pytest.fixture
def folder(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    (tmp_path / "inner").mkdir()
    return tmp_path


def spellings(folder):
    yield "./database"
    yield "database/"
    yield "database/."
    yield "inner/../database"
    yield str(folder / "database")
    yield Path("database")
    if hasattr(os, "fork"):
        # Windows allows these links only with a permission.
        (folder / "link").symlink_to("database")
        (folder / "inner" / "above").symlink_to("..")
        yield "link"
        yield "inner/above/database"
    if (folder / "DATABASE").exists():
        yield "DATABASE"
        yield str(folder / "DataBase")


@pytest.mark.parametrize("first", ["database", "./database", "inner/../database"])
def test_a_second_spelling_cannot_open_the_same_directory(folder, first):
    store = Store(first)
    insert(store, 1)
    for number, other in enumerate(spellings(folder), 2):
        with pytest.raises(RuntimeError, match=r"(?i)lock|being used") as refused:
            Store(other)
        # The message has the path as the caller wrote it.
        assert os.fspath(other).rstrip("/") in str(refused.value)
        insert(store, number)
    store.close()
    for other in spellings_of_reopening(folder):
        with Store(other) as store:
            assert numbers(store) == list(range(1, number + 1))


def spellings_of_reopening(folder):
    return ["database", "./database", str(folder / "database")]


def test_a_store_stays_in_its_directory_when_the_program_goes_to_another(folder, monkeypatch):
    with Store("database") as store:
        insert(store, 1)
        monkeypatch.chdir(folder / "inner")
        store.parse(data="\n".join(f"<urn:s> <urn:p> {n} ." for n in range(2, 5000)))
        # In the other directory the same words are another store.
        with Store("database") as other:
            insert(other, 7)
    assert sorted(path.name for path in (folder / "inner").iterdir()) == ["database"]
    with Store(folder / "database") as store:
        assert numbers(store) == list(range(1, 5000))
    with Store(folder / "inner" / "database") as other:
        assert numbers(other) == [7]


@pytest.mark.parametrize("missing", ["nowhere/database", "file/database", "file"])
def test_a_directory_that_cannot_be_made_is_named_as_it_was_written(folder, missing):
    (folder / "file").write_text("text")
    with pytest.raises(RuntimeError, match=re.escape(missing)):
        Store(missing)
