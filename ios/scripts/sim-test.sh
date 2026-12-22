#!/usr/bin/env bash
# Build the app and run its UI tests on a simulator named zrig-m0, which this
# script creates if needed, boots, and shuts down. It touches no other device.
# Screenshots and the result bundle are left in $ZRIG_BUILD (default ios/.build).
set -euo pipefail
cd "$(dirname "$0")/.."
build=${ZRIG_BUILD:-$PWD/.build}
name=zrig-m0
mkdir -p "$build"

xcodegen=$(scripts/bootstrap.sh)
"$xcodegen" generate --spec ZrigApp/project.yml

udid=$(xcrun simctl list devices available -j | python3 -I -c '
import json, sys
devices = json.load(sys.stdin)["devices"]
print(next((d["udid"] for ds in devices.values() for d in ds if d["name"] == sys.argv[1]), ""))
' "$name")

if [ -z "$udid" ]; then
  # Newest installed iOS runtime, and an iPhone it supports.
  choice=$(xcrun simctl list runtimes -j | python3 -I -c '
import json, sys
runtimes = [r for r in json.load(sys.stdin)["runtimes"]
            if r.get("isAvailable") and r["identifier"].split(".")[-1].startswith("iOS-")]
runtime = max(runtimes, key=lambda r: [int(p) for p in r["version"].split(".")])
phones = [t for t in runtime["supportedDeviceTypes"] if t.get("productFamily") == "iPhone"]
phone = next((t for t in phones if t["name"] == "iPhone 17"), phones[-1])
print(phone["identifier"], runtime["identifier"])
')
  read -r type runtime <<<"$choice"
  udid=$(xcrun simctl create "$name" "$type" "$runtime")
fi

trap 'xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true' EXIT
xcrun simctl bootstatus "$udid" -b

result=$build/ZrigApp.xcresult
rm -rf "$result" "$build/screenshots"
status=0
xcodebuild test -project ZrigApp/ZrigApp.xcodeproj -scheme ZrigApp \
  -destination "id=$udid" -derivedDataPath "$build/derived" \
  -resultBundlePath "$result" -jobs 6 || status=$?
if [ -d "$result" ]; then
  xcrun xcresulttool export attachments --path "$result" --output-path "$build/screenshots" || true
fi
exit "$status"
