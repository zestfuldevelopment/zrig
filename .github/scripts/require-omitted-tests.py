#!/usr/bin/env python3
"""Fail unless standalone.toml lists every test file that its build leaves out.

Those are the Rust files with a test marked `ignore`, the Swift test files, and
the Python test files (`*_test.py`, `test_*.py`) outside `.github`.
Tests compiled for only some systems are not counted.
"""

import pathlib
import re
import subprocess
import sys
import tomllib

root = pathlib.Path(__file__).resolve().parents[2]
members = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["members"]
ignore = re.compile(r"^\s*#\[\s*(ignore\b|cfg_attr\b.*\bignore\b)", re.M)

needed = {
    source.relative_to(root).as_posix()
    for pattern in members
    for member in root.glob(pattern)
    for source in member.rglob("*.rs")
    if ignore.search(source.read_text(encoding="utf-8"))
}
needed |= {p.relative_to(root).as_posix() for p in (root / "ios").glob("*/*Tests/**/*Tests.swift")}
# Tracked files only, so that nothing a build downloaded or wrote is asked for.
python = subprocess.run(
    ["git", "-C", str(root), "ls-files", "-z", "--", "*_test.py", "test_*.py", "*/test_*.py"],
    check=True, capture_output=True,
).stdout.decode()
needed |= {name for name in python.split("\0") if name and not name.startswith(".github/")}

declared = tomllib.loads((root / "standalone.toml").read_text(encoding="utf-8"))
listed = {entry["file"] for entry in declared.get("omitted_tests", [])}

for name in sorted(needed - listed):
    print(f"::error::{name} has tests that standalone.toml's build leaves out, and no [[omitted_tests]] entry")
for name in sorted(listed - needed):
    print(f"::error::standalone.toml has an [[omitted_tests]] entry for {name}, which has no test left out")
if needed != listed or not needed:
    sys.exit(1)
print(f"{len(needed)} files with tests left out, each listed")
