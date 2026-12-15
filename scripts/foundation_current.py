"""Measure the current closed upgrade case using successful original artifacts."""

import argparse
from pathlib import Path

from foundation_current_inputs import CASE
from foundation_upgrade import compare


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    compare(parser.parse_args().output.resolve(), case=CASE)


if __name__ == "__main__":
    main()
