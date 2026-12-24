#!/usr/bin/env bash
# Every iOS check that needs no simulator. Run on macOS with Xcode.
#   1. the linked run's comparison and the UI tests' record  2. package tests  3. generate the project
#   4. type-check the app and UI tests
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
mkdir -p "$build"

# Shared files may be taken from somewhere other than this checkout.
for variable in ZRIG_FIXTURES ZRIG_HANDSHAKE_VECTORS; do
  if [ -n "${!variable:-}" ]; then
    path=${!variable}
    export "$variable=$(cd "$(dirname "$path")" && pwd)/$(basename "$path")"
  fi
done

python3 -I scripts/linked_compare_test.py
python3 -I scripts/ui_record_test.py

swift test --package-path ZrigKit --scratch-path "$build/zrigkit" --jobs 6

xcodegen=$(scripts/bootstrap.sh)
"$xcodegen" generate --spec ZrigApp/project.yml

# Type-check against the simulator SDK. This does not need a simulator, and it
# is not a substitute for building and running the app on one.
sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
target=arm64-apple-ios17.0-simulator
# Both as a debug build has them: the app reads things ZrigKit has only there.
# release-check.sh builds the release.
xcrun swiftc -sdk "$sdk" -target "$target" -swift-version 6 -D DEBUG -parse-as-library \
  -emit-module -module-name ZrigKit -emit-module-path "$build/ZrigKit.swiftmodule" \
  ZrigKit/Sources/ZrigKit/*.swift
xcrun swiftc -sdk "$sdk" -target "$target" -swift-version 6 -D DEBUG -parse-as-library \
  -I "$build" -typecheck ZrigApp/Sources/*.swift
platform=$(xcrun --sdk iphonesimulator --show-sdk-platform-path)
xcrun swiftc -sdk "$sdk" -target "$target" -swift-version 6 -parse-as-library \
  -F "$platform/Developer/Library/Frameworks" -I "$platform/Developer/usr/lib" \
  -typecheck ZrigApp/UITests/*.swift
echo "ios checks passed"
