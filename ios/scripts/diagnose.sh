#!/usr/bin/env bash
# Diagnostic for ZRIG-48, never merged: the first letter typed into a fresh app,
# in a field with none of our code and in the app's answer field, on a simulator
# erased and booted just before, as the first UI test of a CI job is.
set -uo pipefail
cd "$(dirname "$0")/.."
build=$PWD/.build
mkdir -p "$build"
test=ZrigAppUITests/SampleShellTests/testFirstLetterTrials

xcodegen=$(scripts/bootstrap.sh) || exit 1
"$xcodegen" generate --spec ZrigApp/project.yml || exit 1
udid=$(scripts/simulator.sh) || exit 1
args=(-project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp -destination "id=$udid"
  -derivedDataPath "$build/derived" -jobs 6)
xcodebuild build-for-testing "${args[@]}" > "$build/build.log" 2>&1 || { tail -60 "$build/build.log"; exit 1; }
bare=$build/derived/Build/Products/Debug-iphonesimulator/BareField.app
[ -d "$bare" ] || { echo "no $bare"; exit 1; }

for i in $(seq 1 30); do
  if [ "$SECONDS" -gt 5700 ]; then
    echo "stopped before cold run $i: out of time"
    break
  fi
  if [ $((i % 2)) -eq 1 ]; then first=bare; else first=ours; fi
  xcrun simctl shutdown "$udid" > /dev/null 2>&1
  xcrun simctl erase "$udid" || exit 1
  xcrun simctl bootstatus "$udid" -b > /dev/null || exit 1
  xcrun simctl install "$udid" "$bare" || exit 1
  log=$build/cold-$i.log
  start=$SECONDS
  TEST_RUNNER_ZRIG_FIRST=$first xcodebuild test-without-building "${args[@]}" -only-testing:"$test" > "$log" 2>&1
  status=$?
  echo "== cold-$i: $first first, exit $status, $((SECONDS - start)) s"
  grep -E "^ZRIG-" "$log" | cut -c1-1500 | tee -a "$build/trials.txt" | sed "s/^/cold-$i /"
  grep -E "^Test Case .*' (passed|failed)|error: -\[" "$log" | cut -c1-600
  if [ "$status" -ne 0 ] || ! grep -q "^ZRIG-TRIAL:" "$log"; then
    echo "::group::cold-$i: the test's log"
    tail -150 "$log"
    echo "::endgroup::"
  fi
done

# How many trials of each kind, and of those how many did not hold what was typed.
for kind in bare ours; do
  total=$(grep -c "^ZRIG-TRIAL: [0-9]* $kind focus" "$build/trials.txt")
  whole=$(grep "^ZRIG-TRIAL: [0-9]* $kind focus" "$build/trials.txt" | grep -ci "got \[teh\]")
  first=$(grep "^ZRIG-TRIAL: [0-9]* $kind focus" "$build/trials.txt" | grep -vci "got \[t")
  echo "RESULT $kind: $total trials, $((total - whole)) did not hold 'teh', of which $first lost the first letter."
done
