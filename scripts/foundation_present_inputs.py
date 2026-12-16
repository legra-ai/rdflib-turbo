"""Closed current-main and optimized foundation upgrade acceptance inputs."""

from types import MappingProxyType

from foundation_final_inputs import RANGES as HISTORICAL_RANGES
from foundation_final_inputs import FinalFoundationCase

RANGES = MappingProxyType({arm: HISTORICAL_RANGES["head"] for arm in ("base", "head")})


class PresentFoundationCase(FinalFoundationCase):
    """Both originals require current test floors, inactive during measurement."""

    def declared_ranges(self):
        return RANGES


CASE = PresentFoundationCase(
    base="62c72f63f76f1117dcc932ff084cd0c7d67d4fdf",
    head="951d2f158f73c00d084abe28d7afb6378349e983",
    run=49772855245,
    versions={"base": "0.2.2", "head": "0.2.2"},
    cohorts={
        "base": {
            "datalog-structural-model": "3.2.42",
            "rdf-reasoning": "2.23.5",
            "rdf-structural-model": "0.7.31",
            "shacl-structural-model": "6.5.21",
            "iri-rfc3987": "0.3.21",
            "inference-engine": "0.1.2",
            "store-facade-model": "0.2.34",
            "xsd-datatypes": "0.1.0-alpha.4",
        },
        "head": {
            "datalog-structural-model": "3.2.45",
            "rdf-reasoning": "2.23.11",
            "rdf-structural-model": "0.7.31",
            "shacl-structural-model": "6.5.23",
            "iri-rfc3987": "0.3.22",
            "inference-engine": "0.1.3",
            "store-facade-model": "0.2.35",
            "xsd-datatypes": "0.1.0-alpha.5",
        },
    },
)
