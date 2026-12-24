#!/usr/bin/env bash
# Diagnostic for ZRIG-48, never merged: "--" against "??" and "!!" in the answer
# field, each cycle on a simulator erased and booted just before.
set -uo pipefail
cd "$(dirname "$0")/.."
build=$PWD/.build
mkdir -p "$build"
test=ZrigAppUITests/SampleShellTests/testSignStalls

xcodegen=$(scripts/bootstrap.sh) || exit 1
"$xcodegen" generate --spec ZrigApp/project.yml || exit 1
udid=$(scripts/simulator.sh) || exit 1
trap 'xcrun simctl shutdown "$udid" > /dev/null 2>&1 || true' EXIT
args=(-project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp -destination "id=$udid"
  -derivedDataPath "$build/derived" -jobs 6)
xcodebuild build-for-testing "${args[@]}" > "$build/build.log" 2>&1 || { tail -60 "$build/build.log"; exit 1; }

for i in $(seq 1 12); do
  if [ "$SECONDS" -gt 2100 ]; then
    echo "stopped before cycle $i: out of time"
    break
  fi
  xcrun simctl shutdown "$udid" > /dev/null 2>&1
  xcrun simctl erase "$udid" || exit 1
  xcrun simctl bootstatus "$udid" -b > /dev/null || exit 1
  log=$build/cycle-$i.log
  start=$SECONDS
  TEST_RUNNER_ZRIG_FIRST=$((i % 3)) xcodebuild test-without-building "${args[@]}" -only-testing:"$test" > "$log" 2>&1
  status=$?
  echo "== cycle $i: exit $status, $((SECONDS - start)) s"
  grep -E "error: -\[" "$log" | cut -c1-400
  if ! grep -q "^ZRIG-RECORD:" "$log"; then tail -100 "$log"; fi
  python3 -I scripts/stall.py "$i" "$log" "$build/rows.jsonl"
  # The whole record of a trial in which something came over 10 s late.
  python3 -I - "$log" <<'PY'
import re, sys
for line in open(sys.argv[1], errors="replace"):
    if line.startswith("ZRIG-RECORD: "):
        times = [int(t) for t in re.findall(r"\[(\d{13}) ", line)]
        if any(b - a > 10000 for a, b in zip(times, times[1:])):
            print(line.rstrip()[:6000])
PY
done
python3 -I scripts/stall.py summary "$build/rows.jsonl"
