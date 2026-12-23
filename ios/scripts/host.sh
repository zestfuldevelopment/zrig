# Sourced. Sets ZRIG_PORT, ZRIG_SESSION, ZRIG_DEVICE_ID and ZRIG_DEVICE_KEY for
# a host on this machine, from the one line of JSON that the host prints with
# port, device_id, key and session.
#
#   ZRIG_HOST  a program to start: it takes a new directory, and optionally the
#              milliseconds to pause before each step of its script
#   ZRIG_LINE  or a file with the line of a host that is already running
#
# The key stays in variables and the environment: never in arguments or output.
host=
host_work=

# Stops the host if this script started it. It may have ended already, since a
# Ctrl-C reaches it too, and it is waited for before its folder, which holds the
# phone's key, is removed.
stop_host() {
  if [ -n "$host" ]; then
    kill "$host" 2>/dev/null || true
    wait "$host" 2>/dev/null || true
  fi
  # The demo host's scripted provider counts its own starts and what reached it.
  local record=$host_work/session.provider.txt
  if [ -n "$host_work" ] && [ -f "$record" ]; then
    echo "the provider's record: $(grep -c '^started' "$record") start(s), $(grep -c '^received' "$record") message(s) or answer(s) received"
    echo "commands it ran: $(sed -n 's/^ran //p' "$record" | paste -sd, -)"
  fi
  [ -n "$host_work" ] && rm -rf "$host_work"
  return 0
}

# $1: the pause in milliseconds, or nothing. Call this from the script's own
# shell, after `trap stop_host EXIT`.
use_host() {
  local line=${ZRIG_LINE:-}
  if [ -z "$line" ]; then
    : "${ZRIG_HOST:?set ZRIG_HOST to a host program, or ZRIG_LINE to the line of a running host}"
    host_work=$(mktemp -d)
    line=$host_work/line
    (umask 077 && exec "$ZRIG_HOST" "$host_work/session" ${1:+"$1"} >"$line" 2>"$host_work/host.log") &
    host=$!
    for _ in $(seq 100); do
      [ -s "$line" ] && break
      kill -0 "$host" 2>/dev/null || break
      sleep 0.1
    done
    [ -s "$line" ] || { echo "the host did not start:" >&2; cat "$host_work/host.log" >&2; return 1; }
  fi
  field() { python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$line" "$1"; }
  ZRIG_PORT=$(field port)
  ZRIG_SESSION=$(field session)
  ZRIG_DEVICE_ID=$(field device_id)
  ZRIG_DEVICE_KEY=$(field key)
}
