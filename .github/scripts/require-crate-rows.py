#!/usr/bin/env python3
"""Fail unless every directory under crates/ has a row in CONTRIBUTING.md."""

import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parents[2]
text = (root / "CONTRIBUTING.md").read_text(encoding="utf-8")
rows = set(re.findall(r"^\| \[`[^`]+`\]\(crates/([^)/]+)\) \|", text, re.M))
crates = {p.name for p in (root / "crates").iterdir() if (p / "Cargo.toml").is_file()}

for name in sorted(crates - rows):
    print(f"::error::crates/{name} has no row in the Development table of CONTRIBUTING.md")
for name in sorted(rows - crates):
    print(f"::error::CONTRIBUTING.md lists crates/{name}, which does not exist")
if crates != rows or not crates:
    sys.exit(1)
print(f"{len(crates)} crates, each with a row")
