#!/usr/bin/env bash
# Activation passes the system pmset. The fixture passes its own command.
set -euo pipefail

wanted=$1
pmset=$2
capabilities=$("$pmset" -g cap)
if [[ "$capabilities" =~ (^|[[:space:]])autorestartatconnect($|[[:space:]]) ]]; then
  key=autorestartatconnect
elif [[ "$wanted" == 1 ]]; then
  if [[ ! "$capabilities" =~ (^|[[:space:]])autorestart($|[[:space:]]) ]]; then
    echo "This Mac reports no automatic restart capability. Leaving power settings unchanged."
    exit 0
  fi
  key=autorestart
else
  exit 0
fi

read_ac_setting() {
  "$pmset" -g custom | /usr/bin/awk -v key="$key" '
    /^AC Power:/ { ac = 1; next }
    /^[^[:space:]]/ { ac = 0 }
    ac && $1 == key { print $2 }
  '
}

current=$(read_ac_setting)
if [[ "$current" != "$wanted" ]]; then
  "$pmset" -c "$key" "$wanted"
  current=$(read_ac_setting)
  if [[ "$current" != "$wanted" ]]; then
    echo "pmset did not keep $key=$wanted (reads '$current')" >&2
    exit 1
  fi
fi
if [[ "$key" == autorestart ]]; then
  echo "This Mac's pmset -g cap has no autorestartatconnect, so start on power connect is unsupported here and restart after power failure is on instead."
fi
