#!/usr/bin/env bash
# Build the app and run its UI tests on a simulator named zrig-m0, which this
# script creates if needed, boots, and shuts down. It touches no other device,
# and does not start while that one is running.
# Screenshots and the result bundle are left in $ZRIG_BUILD (default ios/.build).
# ZRIG_TESTS runs only the tests it names, such as ZrigAppUITests/HostTests, and
# ZRIG_SKIP_TESTS all but those it names. ZRIG_PART, such as -long, goes into the
# names of what is left, so that a second run keeps what the first one left.
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
mkdir -p "$build"

xcodegen=$(scripts/bootstrap.sh)
"$xcodegen" generate --spec ZrigApp/project.yml

udid=$(scripts/simulator.sh)

# Testing would take over the app a person may be using, and then shut it down.
if xcrun simctl list devices booted | grep -qF "$udid"; then
  echo "zrig-m0 is already running. If nobody is using it: xcrun simctl shutdown $udid" >&2
  exit 1
fi

trap 'xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true' EXIT
xcrun simctl bootstatus "$udid" -b

part=${ZRIG_PART:-}
result=$build/ZrigApp$part.xcresult
rm -rf "$result" "$build/screenshots$part"
status=0
log=$build/ui-test$part.log
started=$(date '+%Y-%m-%d %H:%M:%S')
xcodebuild test -project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp \
  -destination "id=$udid" -derivedDataPath "$build/derived" \
  -resultBundlePath "$result" -jobs 6 ${ZRIG_TESTS:+"-only-testing:$ZRIG_TESTS"} \
  ${ZRIG_SKIP_TESTS:+"-skip-testing:$ZRIG_SKIP_TESTS"} 2>&1 | tee "$log" || status=$?

# Taps the simulator lost and a test made again, typed text that showed late, a
# keyboard that never got ready, and what the app recorded before a test failed.
# Said where people will see it.
lost=$(grep -E '^ZRIG-(LOST-TAP|LATE-TEXT|KEYBOARD|HISTORY):' "$log" || true)
if [ -n "$lost" ]; then
  printf '%s\n' "$lost"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '### UI test input that was late or lost, and the record of a failure\n\n```\n%s\n```\n' "$lost" >>"$GITHUB_STEP_SUMMARY"
  fi
fi

# How long each test took, and where the app's main thread answered nobody for
# more than two seconds (MainThreadWatch). A report, which fails nothing.
pauses=$build/app-pauses$part.ndjson
xcrun simctl spawn "$udid" log show --style ndjson --start "$started" \
  --predicate 'subsystem == "dev.zestful.zrig.mobile" AND category == "stall"' >"$pauses" || true
# And, on top, each failed test whose record holds a loss of focus that nothing
# explains. That record is kept in a file of its own, for CI to upload (ZRIG-91).
kept=${RUNNER_TEMP:-$build}/focus-lost$part.txt
rm -f "$kept"
record=$(python3 -I scripts/ui_record.py "$log" "$pauses" "$kept") || record="ZRIG-STALL: the record could not be read"
printf '%s\n' "$record"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  printf '### UI test times, and pauses of the app of more than 2 s\n\n```\n%s\n```\n' "$record" >>"$GITHUB_STEP_SUMMARY"
fi

if [ -d "$result" ]; then
  xcrun xcresulttool export attachments --path "$result" --output-path "$build/screenshots$part" || true
fi

# The shared fixtures on the simulator that is already up, unless ZRIG_TESTS asked
# for only some UI tests.
if [ -z "${ZRIG_TESTS:-}" ]; then
  scripts/sim-replay.sh "$udid" || status=1
fi
exit "$status"
