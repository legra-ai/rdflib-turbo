"""Artifacts must come from the successful, exact reviewed provider run."""

import copy
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort_artifacts import HEAD, RUN, verify_run


def test_only_the_exact_successful_original_run_is_accepted():
    record = {
        "id": RUN,
        "head_sha": HEAD,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
        "repository": {"full_name": "legra-ai/rdflib-turbo"},
        "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
    }
    verify_run(record)
    changes = [
        ("head_sha", "0" * 40),
        ("id", RUN + 1),
        ("status", "in_progress"),
        ("conclusion", "failure"),
        ("event", "workflow_dispatch"),
        ("repository", {"full_name": "unreviewed/repository"}),
        ("head_repository", {"full_name": "unreviewed/fork"}),
    ]
    for key, value in changes:
        changed = copy.deepcopy(record)
        changed[key] = value
        with pytest.raises(ValueError):
            verify_run(changed)
