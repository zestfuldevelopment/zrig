#!/usr/bin/env bash
# The hooks the UI tests use are compiled into debug builds only. Build a release
# one and look. Run after sim-test.sh, whose debug build shows that each name can
# be found where the hook exists.
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}

xcodebuild build -quiet -project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp \
  -configuration Release -destination "generic/platform=iOS Simulator" ARCHS=arm64 \
  -derivedDataPath "$build/release" -jobs 6

debug=$build/derived/Build/Products/Debug-iphonesimulator/ZrigApp.app
release=$build/release/Build/Products/Release-iphonesimulator/ZrigApp.app
test -d "$debug"
test -d "$release"
# The count of Send taps, the planted fault, the sample's withdrawal and stream,
# the sample's history, the record of what the keyboard asked of a field, who took
# a field's focus, and the watch on the main thread.
for hook in sendTaps sample-dead-send sample-vanishing sample-streaming sampleHistory recordTyping \
  whyFocusWasLost MainThreadWatch; do
  if ! grep -rqa -e "$hook" "$debug"; then
    echo "$hook is not found in the debug build, so its absence would show nothing" >&2
    exit 1
  fi
  if grep -rqa -e "$hook" "$release"; then
    echo "$hook is in the release build" >&2
    exit 1
  fi
done
echo "no test hook in the release build"
