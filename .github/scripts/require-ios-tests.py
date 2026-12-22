"""Fail unless both the package tests and the UI tests actually ran and passed.

usage: require-ios-tests.py <log of ios/ci.sh> <xcresulttool test summary JSON>
"""

import json
import re
import sys

# A Swift Testing line for one passed test. The "Test run with N tests" total is
# excluded: it also counts skipped tests. The leading symbol is not matched,
# because a Mac with SF Symbols prints a private-use glyph instead of a tick.
# XCTest's "Executed 0 tests" is ignored because it is printed for a package that
# only uses Swift Testing.
PASSED = re.compile(r"^\S Test (?!run with ).* passed after ")

with open(sys.argv[1], encoding="utf-8", errors="replace") as log:
    package = sum(1 for line in log if PASSED.search(line))
with open(sys.argv[2], encoding="utf-8") as summary:
    ui = json.load(summary).get("passedTests", 0)

print(f"package tests passed: {package}")
print(f"UI tests passed: {ui}")
if package < 1 or ui < 1:
    sys.exit("::error::no passed tests in at least one suite, so this run proves nothing")
