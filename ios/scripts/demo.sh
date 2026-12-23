#!/usr/bin/env bash
# Put the app on the zrig-m0 simulator, attached to a host on this Mac, for a
# person to use. A debug build; the device key goes into the app's environment.
#
#   ZRIG_HOST=/path/to/stand_in ios/scripts/demo.sh [milliseconds]
#   ZRIG_LINE=/path/to/line ios/scripts/demo.sh
#
# The first also starts the host, and Ctrl-C stops it. The second attaches to a
# running host and returns with the app still up. A simulator that this script
# booted is shut down again, unless the app is left there for use.
#
# To disconnect the phone, go to the home screen (drag up from the bottom edge).
# To reconnect, open ZrigApp again. If the app was quit instead, run this again:
# opened from its icon alone it knows no host. ZRIG_HEADLESS=1 opens no window.
# The window is Device Hub's from Xcode 27, and Simulator's before it.
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
mkdir -p "$build"
. scripts/host.sh

xcodegen=$(scripts/bootstrap.sh)
"$xcodegen" generate --spec ZrigApp/project.yml
udid=$(scripts/simulator.sh)

booted=
handed_over=
finish() {
  if [ -n "$booted" ] && [ -z "$handed_over" ]; then
    xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true
  fi
  stop_host
}
trap finish EXIT
trap 'exit 0' INT TERM

running=$(xcrun simctl list devices booted)
case $running in
  *"$udid"*) ;;
  *) booted=1 ;;
esac
xcrun simctl bootstatus "$udid" -b
[ -n "${ZRIG_HEADLESS:-}" ] || open "devices://device/open?id=$udid" 2>/dev/null || open -a Simulator
xcodebuild build -quiet -project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp \
  -destination "id=$udid" -derivedDataPath "$build/derived" -jobs 6
xcrun simctl install "$udid" "$build/derived/Build/Products/Debug-iphonesimulator/ZrigApp.app"

use_host "${1:-}"
# simctl hands a SIMCTL_CHILD_ variable to the app without the prefix.
SIMCTL_CHILD_ZRIG_PORT=$ZRIG_PORT \
  SIMCTL_CHILD_ZRIG_SESSION=$ZRIG_SESSION \
  SIMCTL_CHILD_ZRIG_DEVICE_ID=$ZRIG_DEVICE_ID \
  SIMCTL_CHILD_ZRIG_DEVICE_KEY=$ZRIG_DEVICE_KEY \
  xcrun simctl launch --terminate-running-process "$udid" dev.zestful.zrig.mobile

if [ -n "$host" ]; then
  echo "The app is attached. Ctrl-C stops the host${booted:+ and the simulator}."
  wait "$host"
else
  handed_over=1
  echo "The app is attached. To stop the simulator: xcrun simctl shutdown $udid"
fi
