#!/usr/bin/env bash
# A failed profile sync fails the rebuild, but only after rebuild.sh has
# finished its other steps (owner, 2026-12-19). Activation runs the sync and
# carries on whatever happens; only a success leaves evidence, the time it
# finished, in STAMP. rebuild.sh runs `check` last with the time it started,
# so a failure, an unfinished sync or a stamp that cannot be written all fail.
#
#   sync-gate.sh record STAMP LOG COMMAND...  run COMMAND; stamp a success
#   sync-gate.sh check STAMP LOG SINCE        exit 1 without a stamp >= SINCE
set -uo pipefail

usage() {
  echo "usage: sync-gate.sh record STAMP LOG COMMAND... | check STAMP LOG SINCE" >&2
  exit 2
}
[[ $# -ge 3 ]] || usage
action=$1 stamp=$2 log=$3
name=${SYNC_NAME:-nix-mdm}
shift 3

case $action in
record)
  # Never abort activation: every outcome below returns 0.
  umask 077
  # Discard an earlier success, even if two records share the same second.
  : >"$stamp" || echo "error: cannot invalidate $stamp" >&2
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
    if ! { date +%s >"$stamp" && chmod 0644 "$stamp"; }; then
      echo "error: cannot write $stamp; the rebuild will report the sync as failed" >&2
    fi
  else
    echo "error: $name sync failed (exit $status), see $log" >&2
    echo "$name sync failed during activation (exit $status)" >>"$log" || true
  fi
  exit 0
  ;;
check)
  [[ $# -eq 1 && "$1" =~ ^[0-9]+$ ]] || usage
  since=$1 done=
  [[ -r "$stamp" ]] && done=$(<"$stamp")
  if ! [[ "$done" =~ ^[0-9]+$ && "$done" -ge "$since" ]]; then
    echo "ERROR: activation finished, but no $name sync succeeded during this rebuild; see $log." >&2
    exit 1
  fi
  ;;
*)
  usage
  ;;
esac
