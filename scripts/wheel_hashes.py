"""Show that the wheel that a reviewer can download before the tests is the one that was tested."""

import argparse
import hashlib
from pathlib import Path


def hashes(directory):
    """One line for each wheel, as sha256sum writes it."""
    wheels = sorted(Path(directory).glob("*.whl"))
    if not wheels:
        raise SystemExit(f"No wheel in {directory}")
    return "".join(
        f"{hashlib.sha256(wheel.read_bytes()).hexdigest()}  {wheel.name}\n" for wheel in wheels
    )


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=["untested", "tested"])
    parser.add_argument("record", type=Path, help="file that keeps the hashes between the steps")
    parser.add_argument("--directory", type=Path, default=Path("dist"))
    options = parser.parse_args(arguments)
    found = hashes(options.directory)
    print(f"SHA-256 of the {options.step} wheel:\n{found}", end="", flush=True)
    if options.step == "untested":
        options.record.write_text(found, encoding="utf-8")
    elif options.record.read_text(encoding="utf-8") != found:
        raise SystemExit("The tested wheel is not the one that was uploaded before the tests")


if __name__ == "__main__":
    main()
