#!/usr/bin/env bash
# Print the ID of the simulator named zrig-m0, creating it if needed. These
# scripts use no other device.
set -euo pipefail
name=zrig-m0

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
printf '%s\n' "$udid"
