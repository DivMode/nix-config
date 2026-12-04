#!/usr/bin/env bash
#
# Run a command while holding the machine-wide nix-config rebuild lock.
#
# rebuild.sh and update.sh (nixup) re-execute themselves through this, so two
# sessions cannot interleave a checkout's changes, its build and its
# activation (#345). The lock is per user, because the build runs unprivileged
# and every agent session runs as the owner. The command runs with
# NIX_CONFIG_REBUILD_LOCKED=1, so a rebuild.sh that nixup starts does not wait
# for the lock nixup already holds.
#
# Usage: with-rebuild-lock.sh <command> [args...]

set -euo pipefail

lock_file="$HOME/Library/Caches/nix-config-rebuild.lock"
mkdir -p "${lock_file%/*}"
# The probe only decides whether to print the waiting line; lockf below takes
# the lock and holds it until the command exits.
/usr/bin/lockf -ks -t 0 "$lock_file" /usr/bin/true || {
  lock_status=$?
  if [[ "$lock_status" != 75 ]]; then
    printf 'error: could not lock %s (exit %s)\n' "$lock_file" "$lock_status" >&2
    exit "$lock_status"
  fi
  printf '==> Waiting for another nix-config rebuild to finish\n' >&2
}
export NIX_CONFIG_REBUILD_LOCKED=1
exec /usr/bin/lockf -k "$lock_file" "$@"
