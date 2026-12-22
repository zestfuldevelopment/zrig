#!/usr/bin/env bash
# Every iOS check that needs no simulator. Run on macOS with Xcode.
#   1. package tests  2. generate the project  3. type-check the app and UI tests
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
mkdir -p "$build"

# Point these at copies of shared files that are not in this checkout yet.
for variable in ZRIG_FIXTURES ZRIG_HANDSHAKE_VECTORS; do
  if [ -n "${!variable:-}" ]; then
    path=${!variable}
    export "$variable=$(cd "$(dirname "$path")" && pwd)/$(basename "$path")"
  fi
done

swift test --package-path ZrigKit --scratch-path "$build/zrigkit" --jobs 6

xcodegen=$(scripts/bootstrap.sh)
"$xcodegen" generate --spec ZrigApp/project.yml

# Type-check against the simulator SDK. This does not need a simulator, and it
# is not a substitute for building and running the app on one.
sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
target=arm64-apple-ios17.0-simulator
xcrun swiftc -sdk "$sdk" -target "$target" -swift-version 6 -parse-as-library \
  -emit-module -module-name ZrigKit -emit-module-path "$build/ZrigKit.swiftmodule" \
  ZrigKit/Sources/ZrigKit/*.swift
xcrun swiftc -sdk "$sdk" -target "$target" -swift-version 6 -D DEBUG -parse-as-library \
  -I "$build" -typecheck ZrigApp/Sources/*.swift
platform=$(xcrun --sdk iphonesimulator --show-sdk-platform-path)
xcrun swiftc -sdk "$sdk" -target "$target" -swift-version 6 -parse-as-library \
  -F "$platform/Developer/Library/Frameworks" -I "$platform/Developer/usr/lib" \
  -typecheck ZrigApp/UITests/*.swift
echo "ios checks passed"
