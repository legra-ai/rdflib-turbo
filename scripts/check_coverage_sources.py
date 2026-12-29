"""Check native-coverage-sources.json, the source files that coverage may leave out.

Each entry has the hash of a file without executable code. This needs no build, so it runs in
the commit hook (--staged) and at the start of CI. The coverage job finds a file without
measurements that has no entry.
"""

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

INVENTORY = "native-coverage-sources.json"
OWNED = re.compile(r"(src|crates/[^/]+/src)/.+\.rs")


def problems(inventory, read):
    """What is wrong with the entries; `read` gives the content of a file, or None."""
    found = []
    for name, entry in inventory.items():
        content = read(name)
        if content is None:
            found.append(f"{name}: the file is gone. Remove its entry.")
        elif not OWNED.fullmatch(name):
            found.append(f"{name}: not one of our source files. Remove its entry.")
        elif (digest := hashlib.sha256(content).hexdigest()) != entry["sha256"]:
            found.append(
                f"{name}: changed. If it still has no executable code, set its sha256 to {digest}. "
                "Otherwise remove its entry."
            )
    return found


def git(root, *arguments):
    return subprocess.run(["git", *arguments], cwd=root, capture_output=True, check=False)


def staged_reader(root):
    def read(name):
        result = git(root, "show", f":{name}")
        return result.stdout if result.returncode == 0 else None

    return read


def work_tree_reader(root):
    def read(name):
        path = root / name
        return path.read_bytes() if path.is_file() else None

    return read


def check(root, staged=False):
    read = staged_reader(root) if staged else work_tree_reader(root)
    inventory = json.loads(read(INVENTORY))
    if staged:
        result = git(root, "diff", "--cached", "--name-only", "--no-renames", "-z")
        if result.returncode != 0:
            return [f"git diff failed: {result.stderr.decode().strip()}"]
        changed = set(result.stdout.decode().split("\0"))
        if not changed & {INVENTORY, *inventory}:
            return []
    return problems(inventory, read)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--staged", action="store_true", help="check what a commit would have")
    arguments = parser.parse_args()
    found = check(Path(__file__).resolve().parents[1], arguments.staged)
    for problem in found:
        print(f"{INVENTORY}: {problem}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
