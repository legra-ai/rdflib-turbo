"""A store on disk that is opened for reading only."""

import subprocess
import sys

import pytest
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Graph, Store

S, P = URIRef("urn:s"), URIRef("urn:p")
INSERT = "INSERT DATA { <urn:s> <urn:p> 2 }"


@pytest.fixture
def path(tmp_path):
    with Store(tmp_path / "database") as store:
        store.parse(data="<urn:s> <urn:p> 1 .")
    return tmp_path / "database"


def test_every_read_works_and_every_write_is_an_error(path):
    with Store.read_only(path) as store:
        graph, dataset = Graph(store=store), Dataset(store=store)
        for write in (
            lambda: store.update(INSERT),
            lambda: store.update("CLEAR ALL"),
            lambda: store.parse(data="<urn:s> <urn:p> 2 ."),
            lambda: store.infer(),
            lambda: store.transaction().__enter__(),
            lambda: graph.add((S, P, Literal(2))),
            lambda: graph.remove((S, P, None)),
            lambda: dataset.parse(data="<urn:s> <urn:p> 2 ."),
            lambda: dataset.remove((S, P, None)),
        ):
            with pytest.raises(RuntimeError, match="opened read-only"):
                write()
        assert len(store) == 1
        assert store.query("ASK { <urn:s> <urn:p> 1 }")
        assert list(dataset.triples((None, None, None))) == [(S, P, Literal(1))]
        assert "urn:s" in store.serialize()
    with pytest.raises(RuntimeError, match="closed"):
        len(store)
    with Store(path) as store:
        assert len(store) == 1


def test_several_readers_have_it_open_in_one_process_and_in_others(path):
    program = """
import sys
from rdflib_turbo import Store
with Store.read_only(sys.argv[1]) as store:
    print(len(store), flush=True)
    sys.stdin.read()
"""
    with Store.read_only(path) as first, Store.read_only(str(path)) as second:
        readers = [
            subprocess.Popen(
                [sys.executable, "-W", "ignore", "-c", program, str(path)],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                text=True,
            )
            for _ in range(2)
        ]
        # They are all open now.
        assert [reader.stdout.readline() for reader in readers] == ["1\n", "1\n"]
        assert len(first) == len(second) == 1
        for reader in readers:
            reader.communicate(timeout=60)
            assert reader.returncode == 0


def test_the_directory_must_be_a_store(tmp_path):
    (tmp_path / "empty").mkdir()
    (tmp_path / "file").write_text("text")
    for name in ("missing", "empty", "file"):
        with pytest.raises(RuntimeError, match=name):
            Store.read_only(tmp_path / name)
    assert not (tmp_path / "missing").exists()


def test_the_error_has_the_path_as_the_caller_wrote_it(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    (tmp_path / "empty").mkdir()
    with pytest.raises(RuntimeError, match="empty") as refused:
        Store.read_only("./empty")
    assert "./empty" in str(refused.value)
    assert str(tmp_path) not in str(refused.value)


def test_it_stays_in_its_directory_when_the_program_goes_to_another(path, monkeypatch):
    monkeypatch.chdir(path.parent)
    with Store.read_only("database") as store:
        monkeypatch.chdir("/")
        assert len(store) == 1
