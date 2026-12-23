#!/usr/bin/env bash
# Everything CI runs for iOS: package tests and type-check, then the app's UI
# tests on a simulator, then what a release build must not hold. Exits non-zero on any failure. No signing or secrets.
set -euo pipefail
cd "$(dirname "$0")"
scripts/check.sh
scripts/sim-test.sh
scripts/release-check.sh
