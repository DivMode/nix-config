#!/usr/bin/env bash
# A failed sync must make rebuild.sh's final check fail and leave its error in
# the log that check names; a later successful sync must clear it. Recording
# never fails activation. Stand-in commands only, never the real nix-mdm.
set -euo pipefail

gate="$(dirname "$0")/sync-gate.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
marker="$work_dir/sync-failed"
log="$work_dir/sync.log"

bash "$gate" check "$marker" "$log"

# Activation carries on after a failed sync...
bash "$gate" record "$marker" "$log" bash -c 'echo "nanomdm unreachable" >&2; exit 3' 2>"$work_dir/record"
grep -Fq "nix-mdm sync failed (exit 3)" "$work_dir/record"
grep -Fq "nanomdm unreachable" "$log"
# ...and the rebuild then fails, naming the log.
if bash "$gate" check "$marker" "$log" 2>"$work_dir/check"; then
  echo "expected the check to fail after a failed sync" >&2
  exit 1
fi
grep -Fq "$log" "$work_dir/check"

bash "$gate" record "$marker" "$log" true
bash "$gate" check "$marker" "$log"

# A marker that cannot be written still never aborts activation.
bash "$gate" record "$work_dir/missing/sync-failed" "$log" true 2>/dev/null
echo "PASS: a failed sync fails the final check with its error in the log; success clears it; recording never aborts"
