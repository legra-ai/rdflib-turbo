"""Closed source and metadata identities for the final December 16 candidate."""

from types import MappingProxyType

from foundation_current_runtime import RANGES as PREVIOUS_RANGES
from foundation_current_runtime import CurrentFoundationCase
from foundation_upgrade_inputs import BASE, COHORTS

RANGES = MappingProxyType(
    {
        "base": PREVIOUS_RANGES["base"],
        "head": MappingProxyType(
            {"owlrl-turbo": ">=0.2.0a14,<0.3", "pyshacl-turbo": ">=0.10.27,<0.11"}
        ),
    }
)


class FinalFoundationCase(CurrentFoundationCase):
    """New SDK test floors stay inactive in the frozen benchmark runtimes."""

    def declared_ranges(self):
        return RANGES

    def verify_runtimes(self, locks, receipts):
        for lock in locks.values():
            owners = [row for row in lock["package"] if row.get("source") == {"virtual": "."}]
            if len(owners) != 1:
                raise ValueError("Expected one explicit benchmark runtime owner")
            providers = [
                row
                for row in owners[0].get("metadata", {}).get("requires-dist", [])
                if row["name"] == "rdflib-turbo"
            ]
            if len(providers) != 1 or set(providers[0]) != {"name", "path"}:
                raise ValueError("Provider test extras must remain inactive in both runtimes")
            resolved = [
                row for row in owners[0].get("dependencies", []) if row["name"] == "rdflib-turbo"
            ]
            if resolved != [{"name": "rdflib-turbo"}]:
                raise ValueError("Resolved provider test extras must remain inactive")
        super().verify_runtimes(locks, receipts)


CASE = FinalFoundationCase(
    base=BASE,
    head="36b94d84861f78ce6822297c0774a2fbe6051207",
    run=49705765865,
    versions={"base": "0.2.0a71", "head": "0.2.2"},
    cohorts={
        "base": COHORTS["base"],
        "head": {
            "datalog-structural-model": "3.2.43",
            "rdf-reasoning": "2.23.7",
            "rdf-structural-model": "0.7.31",
            "shacl-structural-model": "6.5.21",
            "iri-rfc3987": "0.3.22",
            "inference-engine": "0.1.2",
            "store-facade-model": "0.2.34",
            "xsd-datatypes": "0.1.0-alpha.4",
        },
    },
)
