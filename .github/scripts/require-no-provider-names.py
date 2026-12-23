#!/usr/bin/env python3
"""Fail if a provider is named in, or can be reached from, the shared session code.

It finds names and dependencies, not behaviour: a field that suits only one
provider passes, and stays a question for review.
"""

import json
import pathlib
import subprocess
import sys
import tomllib

root = pathlib.Path(__file__).resolve().parents[2]

PLACES = [
    "crates/zrig-proto",
    "crates/zrig-core",
    "crates/zrig-bridge",
    "fixtures/protocol",
    "docs/design/session-protocol.md",
    "docs/design/bridge.md",
]

# Crates of ours that each may depend on: (any kind of dependency, tests only).
ALLOWED = {
    "zrig-proto": (set(), set()),
    "zrig-core": ({"zrig-proto"}, set()),
    "zrig-bridge": ({"zrig-core", "zrig-provider"}, {"zrig-provider-fake"}),
}

# Every adapter crate adds its own name, so a new one is covered from its first day.
names = {"anthropic", "openai", "chatgpt", "gemini"}
adapters = set()
for manifest in root.glob("crates/*/Cargo.toml"):
    package = tomllib.loads(manifest.read_text(encoding="utf-8"))["package"]["name"]
    if package.startswith("zrig-provider-"):
        adapters.add(package.removeprefix("zrig-provider-").lower())
adapters.discard("fake")
names |= adapters

failures = []
if not adapters:
    failures.append("found no adapter crate to take names from")

checked = 0
for place in PLACES:
    tracked = subprocess.run(
        ["git", "ls-files", "-z", "--", place], cwd=root, capture_output=True, check=True
    ).stdout.decode().split("\0")
    tracked = [path for path in tracked if path]
    if not tracked:
        failures.append(f"{place} has no tracked file; update this check if it moved")
    for path in tracked:
        checked += 1
        for name in sorted(names):
            if name in path.lower():
                failures.append(f"{path}: the file name has '{name}'")
        lines = (root / path).read_bytes().lower().split(b"\n")
        for number, line in enumerate(lines, 1):
            for name in sorted(names):
                if name.encode() in line:
                    failures.append(f"{path}:{number}: names '{name}'")

metadata = json.loads(
    subprocess.run(
        ["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
        cwd=root, capture_output=True, check=True,
    ).stdout
)
packages = {package["name"]: package for package in metadata["packages"]}
for crate, (always, tests) in ALLOWED.items():
    if crate not in packages:
        failures.append(f"{crate} is not a workspace member; update this check if it moved")
        continue
    for dependency in packages[crate]["dependencies"]:
        name, kind = dependency["name"], dependency["kind"]
        ours = name in packages or dependency.get("path") is not None
        if ours and name not in always and not (kind == "dev" and name in tests):
            failures.append(f"{crate} may not depend on {name} ({kind or 'normal'} dependency)")

for failure in failures:
    print(f"::error::{failure}")
if failures:
    sys.exit(1)
print(f"no provider names ({', '.join(sorted(names))}) in {checked} files; dependencies as allowed")
