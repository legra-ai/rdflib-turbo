"""A relative timing pass cannot replace the recorded speedup obligations."""

import copy
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_published_acceptance as published


def records():
    result = []
    for case, spec in published.CASES.items():
        for kind, count in spec["samples"].items():
            for arm in published.schedule(count, spec["order"]):
                wall = (
                    1_000_000 if arm == "reference" else int(1_000_000 / (spec["speedup"] * 1.02))
                )
                result.append(
                    {
                        "case": case,
                        "kind": kind,
                        "arm": arm,
                        "oracle": True,
                        "guard": None,
                        "warmup_complete": kind != "memory",
                        "cpu_ns": wall,
                        "wall_ns": wall,
                        "peak_bytes": 100_000,
                    }
                )
    return result


def test_all_nine_original_claims_need_qualified_reference_samples():
    result = published.acceptance(records())
    assert result["status"] == "PASS"
    assert len(result["summary"]) == 9
    assert {"shared-rdfs-10000", "shared-owlrl-10000"}.issubset(result["summary"])


def test_paired_equality_does_not_certify_a_regressed_published_speedup():
    rows = records()
    for row in rows:
        if row["case"] == "shared-rdfs-10000" and row["kind"] == "time":
            row.update(cpu_ns=100_000, wall_ns=100_000)
    result = published.acceptance(rows)
    assert result["status"] == "NOT_PASSED"
    case = result["summary"]["shared-rdfs-10000"]
    assert case["paired_ratios"]["wall_ns"] == 1
    assert case["status"] == "regression"
    assert case["speedup"] == 1


@pytest.mark.parametrize("defect", ["missing", "extra", "order", "oracle", "guard", "warmup"])
def test_incomplete_or_substituted_protocol_cannot_pass(defect):
    rows = records()
    if defect == "missing":
        rows.pop()
    elif defect == "extra":
        rows.append(copy.deepcopy(rows[-1]))
    elif defect == "order":
        rows[0], rows[1] = rows[1], rows[0]
    elif defect == "oracle":
        rows[0]["oracle"] = False
    elif defect == "guard":
        rows[0]["guard"] = "native identity differs"
    else:
        rows[0]["warmup_complete"] = False
    assert published.acceptance(rows)["status"] == "NOT_PASSED"


def test_unstable_reference_samples_cannot_certify_speedups():
    rows = records()
    rows[0]["wall_ns"] *= 2
    result = published.acceptance(rows)
    assert result["status"] == "NOT_PASSED"
    assert result["summary"][rows[0]["case"]]["status"] == "inconclusive"


def test_absolute_rss_regression_fails_even_with_preserved_speedup():
    rows = records()
    for row in rows:
        if row["case"] == "shared-rdfs-10000" and row["arm"] == "head":
            row["peak_bytes"] = 110_000
    result = published.acceptance(rows)
    assert result["status"] == "NOT_PASSED"
    assert result["summary"]["shared-rdfs-10000"]["status"] == "regression"


def test_nonpositive_timings_fail_instead_of_becoming_an_apparent_speedup():
    rows = records()
    rows[0]["wall_ns"] = 0
    with pytest.raises(ValueError, match="positive"):
        published.acceptance(rows)
