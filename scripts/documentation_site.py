"""Combine GraphArch documentation and measured coverage into one Pages artifact."""

import argparse
import shutil
from pathlib import Path


def assemble(documentation, output):
    documentation, output = documentation.resolve(), output.resolve()
    if (
        documentation == output
        or documentation in output.parents
        or output in documentation.parents
    ):
        raise ValueError("Documentation and coverage must be independent directories")
    for source in documentation.iterdir():
        if source.name in {"reports", "coverage"} or (
            source.suffix in {".svg", ".json"} and (output / source.name).exists()
        ):
            raise ValueError(f"Documentation uses a reserved measurement path: {source.name}")
    home = (documentation / "index.html").read_text(encoding="utf-8")
    measured = (output / "index.html").read_text(encoding="utf-8")
    coverage = output / "coverage"
    coverage.mkdir()
    (coverage / "index.html").write_text(
        measured.replace('src="', 'src="../').replace('href="reports/', 'href="../reports/'),
        encoding="utf-8",
    )
    shutil.copytree(documentation, output, dirs_exist_ok=True)
    if (output / "index.html").read_text(encoding="utf-8") != home:
        raise RuntimeError("Documentation landing page was not installed")
    (output / ".nojekyll").touch()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--documentation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    assemble(args.documentation, args.output)
