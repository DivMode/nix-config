#!/usr/bin/env bash
# The final check passes only on evidence that a sync succeeded during this
# rebuild; a failure leaves its error in the log that check names. Recording
# never fails activation. Stand-in commands only, never the real nix-mdm.
set -euo pipefail

gate="$(dirname "$0")/sync-gate.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
stamp="$work_dir/sync-succeeded"
log="$work_dir/sync.log"

refused() {
  if bash "$gate" check "$1" "$log" "$2" 2>"$work_dir/check"; then
    echo "expected the check to fail: $3" >&2
    exit 1
  fi
  grep -Fq "$log" "$work_dir/check"
}

since=$(date +%s)
# Activation carries on after a failed sync, the error goes to the log, and
# the rebuild then fails.
bash "$gate" record "$stamp" "$log" bash -c 'echo "nanomdm unreachable" >&2; exit 3' 2>"$work_dir/record"
grep -Fq "nix-mdm sync failed (exit 3)" "$work_dir/record"
grep -Fq "nanomdm unreachable" "$log"
refused "$stamp" "$since" "a failed sync"

bash "$gate" record "$stamp" "$log" true
bash "$gate" check "$stamp" "$log" "$since"

# A success from an earlier rebuild is no evidence for this one.
refused "$stamp" $((since + 3600)) "a stamp older than this rebuild"

# A stamp that cannot be written fails closed, and still never aborts activation.
bash "$gate" record "$work_dir/missing/sync-succeeded" "$log" true 2>/dev/null
refused "$work_dir/missing/sync-succeeded" "$since" "an unwritable stamp"
echo "PASS: only a sync that succeeded during this rebuild passes; failures are logged; recording never aborts"
