"""Measure the final declared foundation candidate with the unchanged protocol."""

import argparse
from pathlib import Path

from foundation_final_inputs import CASE
from foundation_final_peers import prepare
from foundation_upgrade import compare

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    compare(parser.parse_args().output.resolve(), case=CASE, peer_preparer=prepare)
