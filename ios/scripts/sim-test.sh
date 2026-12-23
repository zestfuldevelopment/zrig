#!/usr/bin/env bash
# Build the app and run its UI tests on a simulator named zrig-m0, which this
# script creates if needed, boots, and shuts down. It touches no other device.
# Screenshots and the result bundle are left in $ZRIG_BUILD (default ios/.build).
# ZRIG_TESTS runs only the tests it names, such as ZrigAppUITests/HostTests.
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
mkdir -p "$build"

xcodegen=$(scripts/bootstrap.sh)
"$xcodegen" generate --spec ZrigApp/project.yml

udid=$(scripts/simulator.sh)

trap 'xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true' EXIT
xcrun simctl bootstatus "$udid" -b

result=$build/ZrigApp.xcresult
rm -rf "$result" "$build/screenshots"
status=0
xcodebuild test -project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp \
  -destination "id=$udid" -derivedDataPath "$build/derived" \
  -resultBundlePath "$result" -jobs 6 ${ZRIG_TESTS:+"-only-testing:$ZRIG_TESTS"} || status=$?
if [ -d "$result" ]; then
  xcrun xcresulttool export attachments --path "$result" --output-path "$build/screenshots" || true
fi
exit "$status"
