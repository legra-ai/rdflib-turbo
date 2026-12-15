"""Closed current-upgrade case; historical comparisons retain their own guards."""

from foundation_current_runtime import CurrentFoundationCase
from foundation_upgrade_inputs import BASE, COHORTS, VERSIONS

CASE = CurrentFoundationCase(
    base=BASE,
    head="9522b11d20907a2dc102bf565fdd99c8692d72ee",
    run=49655177762,
    versions=VERSIONS,
    cohorts={
        "base": COHORTS["base"],
        "head": {
            "datalog-structural-model": "3.2.42",
            "rdf-reasoning": "2.23.5",
            "rdf-structural-model": "0.7.31",
            "shacl-structural-model": "6.5.21",
            "iri-rfc3987": "0.3.21",
            "inference-engine": "0.1.1",
            "store-facade-model": "0.2.34",
            "xsd-datatypes": "0.1.0-alpha.4",
        },
    },
)
