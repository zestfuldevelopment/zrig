#!/usr/bin/env bash
# Copy this checkout to a Mac and run a command in it, for hosts without Xcode.
#   ZRIG_MAC=<ssh destination> ios/scripts/mac.sh ios/scripts/check.sh
# ZRIG_MAC_DIR is relative to the remote home (default: zrig-ios-build).
set -euo pipefail
: "${ZRIG_MAC:?set ZRIG_MAC to an ssh destination}"
dir=${ZRIG_MAC_DIR:-zrig-ios-build}
case "$dir" in
  "" | /* | *..* | *[!A-Za-z0-9._/-]*) echo "ZRIG_MAC_DIR must be a plain relative path" >&2; exit 2 ;;
esac
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)

# Only files git would track: no local state, no ignored build output. The
# source copy is replaced; tools and build caches live beside it.
ssh "$ZRIG_MAC" "rm -rf '$dir/src' && mkdir -p '$dir/src'"
(cd "$root" && git ls-files -z --cached --others --exclude-standard -- . ':!.zc-project' |
  while IFS= read -r -d '' file; do
    if [ -e "$file" ]; then printf '%s\0' "$file"; fi
  done |
  rsync -a --from0 --files-from=- ./ "$ZRIG_MAC:$dir/src/")

if [ "$#" -gt 0 ]; then
  # Tools and caches sit beside src/ so the next sync keeps them.
  ssh "$ZRIG_MAC" "cd '$dir/src' && ZRIG_TOOLS=\"\$HOME/$dir/.tools\" ZRIG_BUILD=\"\$HOME/$dir/.build-ios\" $(printf '%q ' "$@")"
fi
