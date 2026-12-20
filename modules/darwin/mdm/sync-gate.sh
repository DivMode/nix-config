#!/usr/bin/env bash
# A failed nix-mdm sync fails the rebuild, but only after rebuild.sh has
# finished its other steps (owner, 2026-12-19). Activation records the outcome
# in MARKER and carries on; rebuild.sh runs `check` last.
#
#   sync-gate.sh record MARKER LOG COMMAND...  run COMMAND; record a failure
#   sync-gate.sh check MARKER LOG              exit 1 if the last sync failed
set -uo pipefail

if [[ $# -lt 3 ]]; then
  echo "usage: sync-gate.sh record|check MARKER LOG [COMMAND...]" >&2
  exit 2
fi
action=$1 marker=$2 log=$3
shift 3

case $action in
record)
  "$@"
  status=$?
  if [[ $status -eq 0 ]]; then
    rm -f "$marker"
  else
    echo "error: nix-mdm sync failed (exit $status), see $log" >&2
    printf 'exit %s\n' "$status" >"$marker"
    chmod 0644 "$marker"
  fi
  ;;
check)
  if [[ -e "$marker" ]]; then
    echo "ERROR: activation succeeded, but nix-mdm sync failed ($(<"$marker")); see $log." >&2
    exit 1
  fi
  ;;
*)
  echo "usage: sync-gate.sh record|check MARKER LOG [COMMAND...]" >&2
  exit 2
  ;;
esac
