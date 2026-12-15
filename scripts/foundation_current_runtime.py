"""Exact current-provider test metadata over one unchanged resolved peer set."""

import copy
import re
from email.parser import Parser
from pathlib import Path
from types import MappingProxyType
from zipfile import BadZipFile, ZipFile

from foundation_case import FoundationCase

PEERS = MappingProxyType({"owlrl-turbo": "0.2.0a13", "pyshacl-turbo": "0.10.25"})
RANGES = MappingProxyType(
    {
        "base": MappingProxyType({"owlrl-turbo": ">=0.2.0a1,<0.3", "pyshacl-turbo": ">=0.5.0"}),
        "head": MappingProxyType(
            {"owlrl-turbo": ">=0.2.0a13,<0.3", "pyshacl-turbo": ">=0.10.25,<0.11"}
        ),
    }
)


def verify_original_metadata(wheel, version, expected):
    """Require the declared ranges in the original provider, not just its lock."""
    try:
        with ZipFile(wheel) as bundle:
            names = [name for name in bundle.namelist() if name.endswith(".dist-info/METADATA")]
            if len(names) != 1:
                raise ValueError("Expected one original provider metadata record")
            fields = Parser().parsestr(bundle.read(names[0]).decode())
    except (BadZipFile, UnicodeDecodeError) as error:
        raise ValueError("Expected readable original provider wheel metadata") from error
    if fields["Name"] != "rdflib-turbo" or fields["Version"] != version:
        raise ValueError("Provider metadata identity differs from the declared original")
    selected = []
    for requirement in fields.get_all("Requires-Dist", []):
        name = re.match(r"[A-Za-z0-9_.-]+", requirement)
        if name and name[0].lower().replace("_", "-") in PEERS:
            selected.append(requirement)
    wire = {f"{name}{specifier} ; extra == 'test'" for name, specifier in expected.items()}
    if len(selected) != len(wire) or set(selected) != wire:
        raise ValueError("Original provider test requirements differ from the declared case")


class CurrentFoundationCase(FoundationCase):
    """The current pair alone declares two provider-owned test-extra changes."""

    def verify_runtimes(self, locks, receipts):
        if set(locks) != set(RANGES) or set(receipts) != set(RANGES):
            raise ValueError("Expected exactly the declared base and head runtime roles")
        prepared = copy.deepcopy(locks)
        for arm, expected in RANGES.items():
            rows = prepared[arm]["package"]
            providers = [row for row in rows if row["name"] == "rdflib-turbo"]
            if len(providers) != 1:
                raise ValueError("Expected one original provider owner")
            verify_original_metadata(Path(receipts[arm]["sdk"]), self.versions[arm], expected)
            requirements = providers[0].get("metadata", {}).get("requires-dist", [])
            for name, specifier in expected.items():
                peers = [row for row in rows if row["name"] == name]
                if len(peers) != 1 or peers[0]["version"] != PEERS[name]:
                    raise ValueError("Expected the exact common compatible test peer")
                declarations = [row for row in requirements if row["name"] == name]
                declaration = {"name": name, "marker": "extra == 'test'", "specifier": specifier}
                if len(declarations) != 1 or declarations[0] != declaration:
                    raise ValueError("Locked provider test requirement differs from its original")
                # Both original ranges admit this one exact peer version. Only
                # these declared inactive test-extra ranges are projected; peer
                # bytes, markers, dependencies and all other settings stay exact.
                declarations[0]["specifier"] = "==" + PEERS[name]
        # Retain original wheel hashing and every historical comparison check.
        super().verify_runtimes(prepared, receipts)
