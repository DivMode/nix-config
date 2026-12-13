#!/usr/bin/env bash
#
# Activate this host's configuration, prompting for the password in a GUI
# dialog rather than on a terminal.
#
# This is the same command documented in docs/operations/rebuild.md, wrapped so
# it can be started from a shell with no controlling terminal. It never calls
# the 1Password CLI or the desktop application: the local.nix backup is saved
# through Connect. First-time setup belongs to setup-mac.sh.

set -euo pipefail

repository="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repository"

replace_live=
if [[ "${1:-}" == --replace-live ]]; then
  replace_live="$1"
  shift
fi
if [[ $# -gt 1 || "${1:-}" == -* ]]; then
  printf 'Usage: %s [--replace-live] [host]\n' "${0##*/}" >&2
  exit 2
fi
host="${1:-example-mac}"

# shellcheck source=scripts/rebuild-lock.sh
. "$repository/scripts/rebuild-lock.sh"

# local.nix is ignored, so a linked worktree has none of its own: use the main
# checkout's, the same machine's same file (as check-private-names.sh does).
local_file="$repository/local.nix"
if [[ ! -f "$local_file" ]]; then
  common_dir="$(git -C "$repository" rev-parse --path-format=absolute --git-common-dir)"
  local_file="$(dirname "$common_dir")/local.nix"
fi
if [[ ! -f "$local_file" ]]; then
  echo "error: $repository/local.nix is missing; see docs/setup/new-mac.md" >&2
  exit 1
fi

if [[ -n "${BAREDECK_TESTED_REV:-}" ]]; then
  cmp -s "$NIX_CONFIG_LOCAL" "$local_file" || { echo "Host settings changed before build" >&2; exit 1; }
else
  export NIX_CONFIG_LOCAL="$local_file"
fi
export SUDO_ASKPASS="$repository/scripts/sudo-askpass.sh"

if [[ -n "${NIX_CONFIG_SETUP_BOOTSTRAP:-}" ]]; then
  echo "error: install-only bootstrap is reserved for the interactive setup wizard, not routine rebuilding." >&2
  exit 1
fi

# Every activation re-asserts the private-name guard, so a fresh clone is
# protected from its first rebuild rather than from whenever someone remembers.
"$repository/scripts/install-hooks.sh"

# This checkout's identity: its path, plus its git directory's inode, which
# changes when a worktree is removed and recreated at the same path.
checkout_id="$(git rev-parse --show-toplevel)#$(stat -f %i "$(git rev-parse --absolute-git-dir)")"

# --replace-live relaxes only the live ancestry check.
revision=$("$repository/scripts/require-pushed.sh" "$repository")
"$repository/scripts/require-current-main.sh" "$repository"
NIX_CONFIG_CHECKOUT_ID="$checkout_id" "$repository/scripts/require-live-ancestor.sh" "$repository" ${replace_live:+"$replace_live"}

if [[ "$(git rev-parse HEAD)" != "$revision" || "${NIX_CONFIG_EXPECTED_REVISION:-$revision}" != "$revision" ]]; then
  echo "Checkout changed before build. Rerun ./scripts/rebuild.sh from the pushed commit." >&2
  exit 1
fi
export NIX_CONFIG_REVISION="$revision"

# Edits and branch switches do not take the rebuild lock. Both Nix calls
# must read the checked commit, even if the checkout changes during the build.
switchSource=$(nix flake prefetch --json "git+file://$repository?rev=$revision" | jq -er .storePath)
if [[ -n "${BAREDECK_TESTED_REV:-}" && "$switchSource" != "$BAREDECK_SOURCE" ]]; then
  echo "Pushed commit differs from the tested BareDeck source" >&2
  exit 1
fi
echo "==> Building $host"
nix build --no-link --impure "path:$switchSource#darwinConfigurations.${host}.system"

echo "==> Activating $host (password dialog will appear)"
# --preserve-env, NOT an `env` wrapper: that measurement (2026-08-14) was made
# when the NOPASSWD rule named darwin-rebuild, and an `env` wrapper made sudo
# prompt. The rule is ALL now (modules/darwin/sudo.nix), which is what lets
# the activation-lock shell below run without a prompt.
#
# SUDO_ASKPASS is preserved alongside NIX_CONFIG_LOCAL and the revision metadata.
# That preserves the helper for the first sudo call only.
#
# Homebrew starts a SECOND, nested sudo for any cask shipping an installer
# script rather than an app bundle. Per sudo(8), SUDO_ASKPASS is used
# automatically "if no terminal is available" — exactly that case — but only if
# the variable is still in the environment by then, and it is not. nix-darwin
# performs a further hop of its own during activation:
#
#   sudo --preserve-env=PATH --user=<user> --set-home ... brew bundle
#
# --preserve-env is a whitelist naming only PATH, so SUDO_ASKPASS is dropped
# there regardless of what this script exports. Passing it from here fixes the
# first hop and cannot fix the second.
#
# Measured 2026-08-21 installing logi-options+: "sudo: a terminal is required
# to read the password", the cask failed, the bundle reported that failure, and
# darwin-rebuild still exited 0 — so activation looked successful with the
# application simply absent. A cask with a sudo installer therefore cannot be
# installed by an unattended activation today. It needs either a terminal, or
# an askpass path declared in sudo.conf(5), which no environment hop can strip.
if [[ -n "${BAREDECK_TESTED_REV:-}" ]]; then
  if ! deliveryReady || ! cmp -s "$NIX_CONFIG_LOCAL" "$local_file"; then
    echo "Checkout or host settings changed before activation" >&2
    exit 1
  fi
fi
changes=$(git status --porcelain --untracked-files=all)
if [[ -n "$changes" || "$(git rev-parse HEAD)" != "$revision" ]]; then
  echo "Checkout changed during build. Commit, push with git push -u origin <branch>, then rerun ./scripts/rebuild.sh." >&2
  exit 1
fi
# Activation holds a root-side lock of its own, and sudo is not handed the
# rebuild lock (9>&-). sudo already closes descriptor 9 in darwin-rebuild, so
# passing it made the sudo front-end the only holder, and a front-end that
# outlived its command kept every later rebuild waiting (#423). The root shell
# below holds the activation lock until darwin-rebuild exits: it defers HUP,
# INT and TERM (which sudo relays to it) rather than dying, and darwin-rebuild
# does not inherit the descriptor. So a rebuild.sh killed mid-activation
# releases the rebuild lock, and the next rebuild waits for the surviving
# activation in rebuild-lock.sh, before its checks. Finding the lock held here
# means an activation began after those checks; activating would act on a
# stale baseline, so this refuses instead of waiting.
activate_locked='exec 9>>/var/run/nix-config-activation.lock || exit
/usr/bin/lockf -s -t 0 9 || { printf "error: another nix-config activation started after this rebuild checked the system; rebuild again\n" >&2; exit 75; }
trap : HUP INT TERM
"$@" 9>&-'
/usr/bin/sudo -A \
  --preserve-env=NIX_CONFIG_LOCAL,NIX_CONFIG_REVISION,SUDO_ASKPASS \
  /bin/sh -c "$activate_locked" sh \
  /run/current-system/sw/bin/darwin-rebuild switch --impure \
  --flake "path:${switchSource}#${host}" 9>&-

# ── Keep the 1Password copy of local.nix current, through Connect ───────────
# The host's local.nix (Connect host, item IDs, AWS profiles: everything a new
# Mac needs) is stored as the Secure Note "nix-config local.nix"
# in the vault named by local.nix's onePassword.vault. It is created or updated
# after every successful activation and read back to verify the exact text.
# Connect cannot write Document items, hence a Secure Note. A failure is loud:
# activation has already succeeded, but the backup is not current.
vault=$(nix eval --impure --raw --expr \
  '(import (builtins.toPath (builtins.getEnv "NIX_CONFIG_LOCAL"))).onePassword.vault or ""')
if [[ -z "$vault" ]]; then
  echo "error: local.nix sets no onePassword.vault, so the local.nix backup has nowhere to go." >&2
  exit 1
fi
note_bin="/etc/profiles/per-user/$(id -un)/bin/nix-config-connect-note"
if [[ -n "${BAREDECK_TESTED_REV:-}" ]] && ! cmp -s "$NIX_CONFIG_LOCAL" "$local_file"; then
  echo "Host settings changed during activation, leaving the backup untouched" >&2
  exit 1
fi
if ! outcome=$("$note_bin" save "$vault" "nix-config local.nix" "$NIX_CONFIG_LOCAL"); then
  echo "ERROR: activation succeeded, but the local.nix backup in 1Password could not be saved through Connect (see above)." >&2
  exit 1
fi
echo "==> local.nix backup in 1Password: $outcome and verified"

# ── Check the macOS CI runners ─────────────────────────────────────────────
# Present only when local.nix declares githubRunners. The launchd supervisor
# keeps the declared count of single-job runners.
mac_check_bin=/run/current-system/sw/bin/nix-config-github-runners-check
if [[ -x "$mac_check_bin" ]]; then
  if ! "$mac_check_bin"; then
    echo "ERROR: activation succeeded, but the macOS runners have fewer JIT runners online or busy than declared (see above)." >&2
    exit 1
  fi
fi

# ── Check the Linux CI runners ─────────────────────────────────────────────
# Present only when local.nix declares ciRunnerVms. The launchd supervisors
# keep each VM's declared count of single-job runners.
vm_check_bin="/etc/profiles/per-user/$(id -un)/bin/nix-config-ci-runner-vm-check"
if [[ -x "$vm_check_bin" ]]; then
  if ! "$vm_check_bin"; then
    echo "ERROR: activation succeeded, but a Linux CI VM has fewer JIT runners online or busy than declared (see above)." >&2
    exit 1
  fi
fi

# Warn, never fail, about a declared kubeconfig this Mac lacks; setup-mac.sh restores them.
"$repository/scripts/kubeconfigs.sh" --check || true

# Warn, never fail, when the 1Password copy of the Connect token is not the one
# in use: a new Mac is set up from that copy, so a replaced token that was never
# stored leaves the next setup with a token that may no longer work.
if ! "/etc/profiles/per-user/$(id -un)/bin/nix-config-connect-store-token" ids >/dev/null; then
  echo "warning: the stored Connect token copy is not the token in use; run: nix-config-connect-store-token store" >&2
fi
