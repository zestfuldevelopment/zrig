#!/usr/bin/env bash
# Fetch the pinned XcodeGen into a prefix (nothing is installed globally) and
# print the path of its binary. Prefix: $ZRIG_TOOLS, default <repo>/../.tools
set -euo pipefail
version=2.49.1
sha256=85a9fc411a8d0c1679093b9cd56f6cc4d6b360758eb8a0819cc730e10730f63b
root=$(cd "$(dirname "$0")/../.." && pwd)
prefix=${ZRIG_TOOLS:-$root/../.tools}
home=$prefix/xcodegen-$version
bin=$home/xcodegen/bin/xcodegen

if [ ! -x "$bin" ]; then
  mkdir -p "$home"
  curl -fsSL -o "$home/xcodegen.zip" \
    "https://github.com/yonaskolb/XcodeGen/releases/download/$version/xcodegen.zip"
  echo "$sha256  $home/xcodegen.zip" | shasum -a 256 -c - >&2
  unzip -q -o "$home/xcodegen.zip" -d "$home"
fi
printf '%s\n' "$bin"
