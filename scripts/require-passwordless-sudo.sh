#!/usr/bin/env bash
# Refuse to activate unless passwordless sudo is in effect, before any sudo
# call can draw a password dialog. modules/darwin/sudo.nix declares it, and
# agents' root reads (sudo -n) depend on it, so a broken entry must stop the
# next rebuild loudly rather than surface later as a failed read or a prompt.
# The argument replaces sudo only in scripts/require-passwordless-sudo-test.sh.
set -euo pipefail

sudo="${1:-/usr/bin/sudo}"
# -k ignores credentials cached earlier (bootstrap.sh caches them before setup
# runs this), so only the NOPASSWD rule itself can pass.
if ! output=$("$sudo" -n -k /usr/bin/true 2>&1); then
  echo "error: passwordless sudo is not in effect: \`sudo -n /usr/bin/true\` failed: ${output:-no message}" >&2
  echo 'modules/darwin/sudo.nix declares it. Stop and report this exact error to the owner; never rerun sudo without -n or by another route.' >&2
  exit 1
fi
