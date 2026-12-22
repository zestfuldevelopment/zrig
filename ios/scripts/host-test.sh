#!/usr/bin/env bash
# Run the UI tests against a host on this machine. ZRIG_HOST is the program to
# start: it takes a new directory and prints one line of JSON with port,
# device_id, key and session. The key goes only to the test run's environment.
#
#   ZRIG_HOST=/path/to/stand_in ios/scripts/host-test.sh [milliseconds]
#
# The host gets the milliseconds as the pause before each step of its script.
# Given them, the test also requires that events were missed while the app was
# away, so make it long enough for that: 1500 does.
#
# ZRIG_IDLE=60 also leaves the session quiet that many seconds first, and requires
# that the connection outlived them.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ZRIG_HOST:?the host program to start}"

work=$(mktemp -d)
host=
finish() {
  [ -n "$host" ] && kill "$host" 2>/dev/null
  rm -rf "$work"
}
trap finish EXIT

umask 077
"$ZRIG_HOST" "$work/session" ${1:+"$1"} >"$work/line" 2>"$work/host.log" &
host=$!
for _ in $(seq 100); do
  [ -s "$work/line" ] && break
  kill -0 "$host" 2>/dev/null || break
  sleep 0.1
done
[ -s "$work/line" ] || { echo "the host did not start:" >&2; cat "$work/host.log" >&2; exit 1; }

field() { python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$work/line" "$1"; }
# xcodebuild hands a TEST_RUNNER_ variable to the tests without the prefix.
TEST_RUNNER_ZRIG_PORT=$(field port)
TEST_RUNNER_ZRIG_SESSION=$(field session)
TEST_RUNNER_ZRIG_DEVICE_ID=$(field device_id)
TEST_RUNNER_ZRIG_DEVICE_KEY=$(field key)
export TEST_RUNNER_ZRIG_PORT TEST_RUNNER_ZRIG_SESSION TEST_RUNNER_ZRIG_DEVICE_ID TEST_RUNNER_ZRIG_DEVICE_KEY
[ -z "${1:-}" ] || export TEST_RUNNER_ZRIG_EXPECT_MISSED=1
[ -z "${ZRIG_IDLE:-}" ] || export TEST_RUNNER_ZRIG_IDLE=$ZRIG_IDLE

scripts/sim-test.sh
