#!/usr/bin/env bash
# A failed nix-mdm sync fails the rebuild, but only after rebuild.sh has
# finished its other steps (owner, 2026-12-19). Activation records the outcome
# in MARKER and carries on; rebuild.sh runs `check` last.
#
#   sync-gate.sh record MARKER LOG COMMAND...  run COMMAND; record a failure
#   sync-gate.sh check MARKER LOG              exit 1 if the last sync failed
set -uo pipefail

usage() {
  echo "usage: sync-gate.sh record|check MARKER LOG [COMMAND...]" >&2
  exit 2
}
[[ $# -ge 3 ]] || usage
action=$1 marker=$2 log=$3
shift 3

case $action in
record)
  # Never abort activation: every outcome below returns 0. The marker is
  # written before the sync and removed only after it succeeds, so a sync
  # that cannot finish, or a marker that cannot be removed, fails the check.
  if ! printf 'did not finish\n' >"$marker" || ! chmod 0644 "$marker"; then
    echo "error: cannot write $marker; a failed nix-mdm sync below would not fail the rebuild" >&2
  fi
  errors=$(mktemp) || errors=/dev/null
  "$@" 2>"$errors"
  status=$?
  if [[ -s "$errors" ]]; then
    cat "$errors" >&2
    # The log the final check names, alongside the webhook and boot runs.
    cat "$errors" >>"$log" || echo "error: cannot append to $log" >&2
  fi
  [[ "$errors" == /dev/null ]] || rm -f "$errors"
  if [[ $status -eq 0 ]]; then
    rm -f "$marker" || echo "error: cannot remove $marker; the rebuild will report a failed sync" >&2
  else
    echo "error: nix-mdm sync failed (exit $status), see $log" >&2
    echo "nix-mdm sync failed during activation (exit $status)" >>"$log" || true
    if ! printf 'exit %s\n' "$status" >"$marker"; then
      echo "error: cannot record the failed sync in $marker" >&2
    fi
  fi
  exit 0
  ;;
check)
  if [[ -e "$marker" ]]; then
    echo "ERROR: activation succeeded, but nix-mdm sync failed ($(<"$marker")); see $log." >&2
    exit 1
  fi
  ;;
*)
  usage
  ;;
esac
