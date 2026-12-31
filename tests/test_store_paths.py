"""One directory has one open store, however its path is written."""

import os
import re
import shutil
import subprocess
import sys
import textwrap
import threading
from pathlib import Path

import pytest
from rdflib_turbo import Store

posix = pytest.mark.skipif(
    not hasattr(os, "fork"), reason="Windows does not move a directory with open files"
)


DATA_VOLUME = "/System/Volumes/Data" if sys.platform == "darwin" else ""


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


def second_path(path):
    "On macOS a path that stays another one without its links, on Linux the same path."
    return Path(DATA_VOLUME + os.path.realpath(path))


def quiet(path, number=1):
    """An open store with one statement, whose files RocksDB leaves alone.

    It tidies them in the background after the first write to a store that was just opened.
    """
    with Store(path) as store:
        insert(store, number)
    return Store(path)


def refused(path):
    with pytest.raises(RuntimeError, match=r"(?i)lock") as error:
        Store(path)
    assert os.fspath(path) in str(error.value)


@posix
def test_a_directory_that_was_renamed_cannot_be_opened_twice(folder):
    store = quiet("database")
    os.rename("database", "moved")
    refused("moved")
    os.symlink("moved", "database")
    for path in ("database", "moved", "inner/../moved", folder / "moved"):
        refused(path)
    # The old path leads to the directory again, so the store can still write.
    insert(store, 2)
    store.close()
    for path in ("moved", "database"):
        with Store(path) as store:
            assert numbers(store) == [1, 2]


@pytest.mark.skipif(sys.platform != "darwin", reason="a second path that only macOS has")
def test_the_second_path_of_the_data_volume_is_the_same_directory(folder):
    second = second_path(folder / "database")
    for first, other in (("database", second), (second, "database")):
        with Store(first) as store:
            assert second.exists()
            refused(other)
            insert(store, 1)
    with Store(second) as store:
        assert numbers(store) == [1]


SECOND_MOUNT = """
from pathlib import Path
from rdflib_turbo import Store
paths = "one/database", "two/database"
for number, (first, other) in enumerate((paths, paths[::-1])):
    with Store(first) as store:
        try:
            Store(other)
        except RuntimeError as error:
            assert "lock" in str(error) and other in str(error), error
        else:
            raise AssertionError("Two stores have opened one directory")
        store.update(f"INSERT DATA {{ <urn:s> <urn:p> {number} }}")
with Store("two/database") as store:
    assert len(store) == 2
"""


def test_a_second_mount_is_the_same_directory(folder):
    mount = ["unshare", "--user", "--map-root-user", "--mount", "sh", "-c"]
    if not shutil.which("unshare") or subprocess.run([*mount, "true"], check=False).returncode:
        pytest.skip("this system does not let a program make a mount of its own")
    (folder / "one").mkdir()
    (folder / "two").mkdir()
    script = 'mount --bind one two && exec "$0" -W ignore -c "$1"'
    command = [*mount, script, sys.executable, textwrap.dedent(SECOND_MOUNT)]
    ran = subprocess.run(command, capture_output=True, text=True, timeout=60)
    assert ran.returncode == 0, ran.stderr


@posix
def test_threads_that_open_one_directory_by_two_paths_get_one_store(folder):
    # While it is open, its first path becomes a link to its second one.
    with Store("database"):
        os.rename("database", "moved")
        os.symlink("moved", "database")
    for number in range(20):
        start = threading.Barrier(8)
        stores = []

        def opens(path, start=start, stores=stores):
            start.wait()
            try:
                stores.append(Store(path))
            except RuntimeError as error:
                assert "lock" in str(error).lower()

        paths = ["database", "moved", "inner/../moved", second_path(folder / "moved")] * 2
        threads = [threading.Thread(target=opens, args=(path,)) for path in paths]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        (store,) = stores
        insert(store, number)
        store.close()
    with Store("moved") as store:
        assert numbers(store) == list(range(20))


def writes(store):
    yield lambda: insert(store, 9)
    yield lambda: store.update("CLEAR ALL")
    yield lambda: store.parse(data="<urn:s> <urn:p> 9 .")
    yield lambda: store.parse(data="\n".join(f"<urn:s:{n}> <urn:p> {n} ." for n in range(5000)))
    yield store.infer


def nothing_can_be_written(store):
    for write in writes(store):
        with pytest.raises(RuntimeError, match=r"is no longer at .*nothing can be written"):
            write()


@posix
@pytest.mark.parametrize("moved", ["database", "above"])
def test_a_store_whose_directory_was_moved_writes_nothing(folder, moved):
    os.mkdir("above")
    path = Path("above/database")
    store = quiet(path)
    if moved == "above":
        os.rename("above", "elsewhere")
        there = Path("elsewhere/database")
    else:
        os.rename(path, "elsewhere")
        there = Path("elsewhere")
    nothing_can_be_written(store)
    refused(there)
    store.close()
    with Store(there) as store:
        assert numbers(store) == [1]
        insert(store, 2)
        assert numbers(store) == [1, 2]


@posix
def test_a_store_writes_nothing_to_another_directory_at_its_path(folder):
    store = quiet("database")
    os.rename("database", "elsewhere")
    os.mkdir("database")
    nothing_can_be_written(store)
    refused("elsewhere")
    store.close()


@posix
def test_a_store_whose_directory_was_deleted_blocks_no_new_one(folder):
    for number in range(5):
        store = quiet("database", number)
        shutil.rmtree("database")
        nothing_can_be_written(store)
        # A new directory often has the number of the last one that was deleted.
        for other in range(5):
            with Store(f"other-{number}-{other}") as another:
                insert(another, other)
                assert numbers(another) == [other]
        store.close()
        with Store("database") as store:
            assert numbers(store) == []
        shutil.rmtree("database")


@pytest.mark.skipif(hasattr(os, "fork"), reason="only Windows refuses this")
def test_windows_does_not_move_the_directory_of_an_open_store(folder):
    os.mkdir("above")
    with Store("above/database") as store:
        insert(store, 1)
        for path in ("above/database", "above"):
            with pytest.raises(PermissionError):
                os.rename(path, "moved")
        insert(store, 2)
        assert numbers(store) == [1, 2]
