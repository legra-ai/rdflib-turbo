"""Input boundary for the separately declared December 15 foundation upgrade.

This validates input consistency, not artifact provenance or performance. The
historical December 9 experiment retains its original, closed input guards.
"""

import argparse
import json
from pathlib import Path

from foundation_case import FoundationCase

BASE = "fe49fb44f0fc9c5daed220deb86153a545b50c02"
HEAD = "01ee592f64195dca39dcd895cb2b69357d45a389"
RUN = 49472275432
VERSIONS = {"base": "0.2.0a71", "head": "0.2.1"}
COHORTS = {
    "base": {
        "datalog-structural-model": "3.2.15",
        "rdf-reasoning": "2.18.0",
        "rdf-structural-model": "0.7.11",
        "shacl-structural-model": "6.5.11",
        "iri-rfc3987": "0.3.15",
        "inference-engine": "0.1.0-alpha.33",
        "store-facade-model": "0.2.21",
    },
    "head": {
        "datalog-structural-model": "3.2.41",
        "rdf-reasoning": "2.23.3",
        "rdf-structural-model": "0.7.30",
        "shacl-structural-model": "6.5.21",
        "iri-rfc3987": "0.3.21",
        "inference-engine": "0.1.0-alpha.39",
        "store-facade-model": "0.2.34",
        "xsd-datatypes": "0.1.0-alpha.3",
    },
}


CASE = FoundationCase(BASE, HEAD, RUN, VERSIONS, COHORTS)


def verify_run(record):
    CASE.verify_run(record)


def verify_models(locks):
    CASE.verify_models(locks)


def verify_runtimes(locks, receipts):
    CASE.verify_runtimes(locks, receipts)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("run-record", "model-locks", "runtime-locks", "receipts"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    verify_run(json.loads(args.run_record.read_text()))
    verify_models(json.loads(args.model_locks.read_text()))
    verify_runtimes(
        json.loads(args.runtime_locks.read_text()), json.loads(args.receipts.read_text())
    )
    print(
        json.dumps(
            {
                "base": BASE,
                "head": HEAD,
                "input_consistency": "accepted",
                "performance": "NOT_MEASURED",
            }
        )
    )


if __name__ == "__main__":
    main()
