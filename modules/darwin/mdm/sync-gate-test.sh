#!/usr/bin/env bash
# A failed sync must make rebuild.sh's final check fail; a later successful
# sync must clear it. Stand-in commands only, never the real nix-mdm.
set -euo pipefail

gate="$(dirname "$0")/sync-gate.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
marker="$work_dir/sync-failed"
log=/var/log/nix-mdm-sync.log

bash "$gate" check "$marker" "$log"

# Activation carries on after a failed sync...
bash "$gate" record "$marker" "$log" bash -c 'exit 3' 2>"$work_dir/record"
grep -Fq "nix-mdm sync failed (exit 3)" "$work_dir/record"
# ...and the rebuild then fails, naming the log.
if bash "$gate" check "$marker" "$log" 2>"$work_dir/check"; then
  echo "expected the check to fail after a failed sync" >&2
  exit 1
fi
grep -Fq "$log" "$work_dir/check"

bash "$gate" record "$marker" "$log" true
bash "$gate" check "$marker" "$log"
echo "PASS: a failed sync fails the final check naming the log; a successful sync clears it"
