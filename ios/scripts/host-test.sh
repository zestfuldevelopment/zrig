#!/usr/bin/env bash
# Run the UI tests against a host on this machine. See host.sh for ZRIG_HOST,
# which starts one, and ZRIG_LINE, which uses one that is already running.
#
#   ZRIG_HOST=/path/to/stand_in ios/scripts/host-test.sh [milliseconds]
#
# Given milliseconds, the test also requires that events were missed while the
# app was away, so make them long enough for that: 1500 does.
#
# ZRIG_IDLE=60 also leaves the session quiet that many seconds first, and requires
# that the connection outlived them.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/host.sh
trap stop_host EXIT
use_host "${1:-}"

# xcodebuild hands a TEST_RUNNER_ variable to the tests without the prefix.
TEST_RUNNER_ZRIG_PORT=$ZRIG_PORT
TEST_RUNNER_ZRIG_SESSION=$ZRIG_SESSION
TEST_RUNNER_ZRIG_DEVICE_ID=$ZRIG_DEVICE_ID
TEST_RUNNER_ZRIG_DEVICE_KEY=$ZRIG_DEVICE_KEY
export TEST_RUNNER_ZRIG_PORT TEST_RUNNER_ZRIG_SESSION TEST_RUNNER_ZRIG_DEVICE_ID TEST_RUNNER_ZRIG_DEVICE_KEY
[ -z "${1:-}" ] || export TEST_RUNNER_ZRIG_EXPECT_MISSED=1
[ -z "${ZRIG_IDLE:-}" ] || export TEST_RUNNER_ZRIG_IDLE=$ZRIG_IDLE

scripts/sim-test.sh
