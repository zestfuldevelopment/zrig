"""Fail unless both the package tests and the UI tests actually ran and passed.

usage: require-ios-tests.py <log of ios/ci.sh> <xcresulttool test summary JSON>...

The UI tests run in parts, with one summary each. Every part must have passed a
test, and together they must account for every UI test in the source, so that
none is left between them.
"""

import json
import re
import sys
from pathlib import Path

# A Swift Testing line for one passed test. The "Test run with N tests" total is
# excluded: it also counts skipped tests. The leading symbol is not matched,
# because a Mac with SF Symbols prints a private-use glyph instead of a tick.
# XCTest's "Executed 0 tests" is ignored because it is printed for a package that
# only uses Swift Testing.
PASSED = re.compile(r"^\S Test (?!run with ).* passed after ")
UI_TEST = re.compile(r"^\s*(?:@MainActor\s+)?func test\w*\(\)", re.MULTILINE)
UI_SOURCES = Path(__file__).resolve().parents[2] / "ios" / "ZrigApp" / "UITests"

with open(sys.argv[1], encoding="utf-8", errors="replace") as log:
    package = sum(1 for line in log if PASSED.search(line))
parts = []
for path in sys.argv[2:]:
    with open(path, encoding="utf-8") as summary:
        parts.append(json.load(summary))
declared = sum(len(UI_TEST.findall(source.read_text(encoding="utf-8"))) for source in UI_SOURCES.glob("*.swift"))

print(f"package tests passed: {package}")
for path, part in zip(sys.argv[2:], parts):
    counts = ", ".join(
        f"{part.get(key, 0)} {name}"
        for key, name in [("passedTests", "passed"), ("expectedFailures", "failed as expected"),
                          ("skippedTests", "skipped"), ("failedTests", "failed")])
    print(f"UI tests of {Path(path).name}: {counts}")
accounted = sum(part.get("totalTestCount", 0) for part in parts)
print(f"UI tests in the source: {declared}, in the results: {accounted}")
if package < 1 or not parts or any(part.get("passedTests", 0) < 1 for part in parts):
    sys.exit("::error::no passed tests in at least one suite, so this run proves nothing")
if accounted != declared:
    sys.exit("::error::the results do not account for every UI test in the source")
