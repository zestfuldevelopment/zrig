#!/usr/bin/env python3
"""Fail unless every workspace member has a row in CONTRIBUTING.md."""

import pathlib
import re
import sys
import tomllib

root = pathlib.Path(__file__).resolve().parents[2]
workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]
members = {
    p.relative_to(root).as_posix()
    for pattern in workspace["members"]
    for p in root.glob(pattern)
    if (p / "Cargo.toml").is_file()
}
text = (root / "CONTRIBUTING.md").read_text(encoding="utf-8")
section = re.search(r"^## Development$(.*?)(?=^## |\Z)", text, re.M | re.S)
rows = set(re.findall(r"^\| \[`[^`]+`\]\(([^)]+?)/?\) \|", section[1] if section else "", re.M))

for name in sorted(members - rows):
    print(f"::error::{name} has no row in the Development table of CONTRIBUTING.md")
for name in sorted(rows - members):
    print(f"::error::CONTRIBUTING.md lists {name}, which is not a workspace member")
if members != rows or not members:
    sys.exit(1)
print(f"{len(members)} workspace members, each with a row")
