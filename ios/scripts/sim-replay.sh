#!/usr/bin/env bash
# Replay the shared fixtures inside a simulator: the test that check.sh runs on
# the Mac itself, on the same files. Takes the ID of a booted simulator.
#
# It then changes one checkpoint in a copy of the fixtures and runs again, which
# must fail. $ZRIG_BUILD/replay.txt is left saying what was compared and where.
set -euo pipefail
udid=$1
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
mkdir -p "$build"
build=$(cd "$build" && pwd)
fixtures=$(cd "${ZRIG_FIXTURES:-../fixtures/protocol/v0}" && pwd)
report=$build/replay.txt
planted=$build/replay-planted
started=$SECONDS

args=(-scheme ZrigKit -destination "id=$udid" -derivedDataPath "$build/replay-derived" -jobs 6)
cd ZrigKit
xcodebuild build-for-testing "${args[@]}" >"$build/replay-build.log" 2>&1 ||
  { tail -60 "$build/replay-build.log"; exit 1; }

# The replay over the fixtures in $1. A variable that begins with TEST_RUNNER_
# reaches the tests without that beginning.
replay() {
  rm -f "$report"
  TEST_RUNNER_ZRIG_FIXTURES=$1 TEST_RUNNER_ZRIG_REPLAY_REPORT=$report \
    xcodebuild test-without-building "${args[@]}" \
    -only-testing:'ZrigKitTests/everyCheckpointMatches()' >"$2" 2>&1
}

# A run that ran nothing passes too, so what it says it did is what counts.
ran() { # the number of files that it has to have read
  [ -f "$report" ] &&
    grep -qE "^fixtures=$1 checkpoints=[1-9][0-9]* device=iPhone[0-9,]+ ios=[0-9.]+ " "$report"
}

count=$(find "$fixtures" -maxdepth 1 -name '*.json' | wc -l | tr -d ' ')

rm -rf "$planted"
cp -R "$fixtures" "$planted"
changed=$(python3 -I - "$planted" <<'PY'
import json, pathlib, sys
for path in sorted(pathlib.Path(sys.argv[1]).glob("*.json")):
    fixture = json.loads(path.read_text())
    for number, step in enumerate(fixture["steps"], 1):
        if "expect" in step:
            step["expect"]["cursor"] = {"incarnation": "inc_planted", "sequence": 1}
            path.write_text(json.dumps(fixture))
            print(f"{path.name} step {number}")
            sys.exit()
sys.exit("no fixture has a checkpoint to change")
PY
)
if replay "$planted" "$build/replay-planted.log"; then
  echo "The replay passed although $changed was changed." >&2
  exit 1
fi
if ! ran "$count" || ! grep -q " from=replay-planted$" "$report"; then
  echo "The replay with $changed changed failed for another reason:" >&2
  tail -60 "$build/replay-planted.log" >&2
  exit 1
fi
echo "replay in the simulator: with $changed changed it fails, as it should"

if ! replay "$fixtures" "$build/replay.log" || ! ran "$count"; then
  tail -80 "$build/replay.log"
  echo "The replay in the simulator failed, or did not run over all $count fixtures." >&2
  exit 1
fi
echo "replay in the simulator: $(cat "$report")"
echo "replay in the simulator: $((SECONDS - started)) s"
