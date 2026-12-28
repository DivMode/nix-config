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

# shellcheck source=scripts/rebuild-lock.sh
. "$repository/scripts/rebuild-lock.sh"
# shellcheck source=scripts/host.sh
. "$repository/scripts/host.sh"
host=$(nix_config_host "${1:-}")
machine=$(nix_config_machine "$host")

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
preserve=NIX_CONFIG_LOCAL,NIX_CONFIG_REVISION
if [[ $host == travel-mac ]]; then
  configured=$(nix eval --impure --raw --expr '
    let local = import (builtins.toPath (builtins.getEnv "NIX_CONFIG_LOCAL"));
    in if local.laptop or false then "travel-macbook" else "travel-mac"')
  if [[ $configured != "$machine" ]]; then
    echo "error: local.nix belongs to a different kind of travel Mac. Check the laptop setting." >&2
    exit 1
  fi
fi
if [[ ${NIX_CONFIG_UNATTENDED:-} == 1 ]]; then
  unset SUDO_ASKPASS
  sudo_mode=-n
  preserve+=,NIX_CONFIG_UNATTENDED
else
  export SUDO_ASKPASS="$repository/scripts/sudo-askpass.sh"
  sudo_mode=-A
  preserve+=,SUDO_ASKPASS
fi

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
# Unattended setup finishes on the commit its own first switch made live, so it
# undoes nothing when main moves during a run. The travel Mac's first run
# stopped here for that reason (2026-12-22 UTC).
if [[ ${NIX_CONFIG_UNATTENDED:-} != 1 || -z ${NIX_CONFIG_EXPECTED_REVISION:-} ]]; then
  "$repository/scripts/require-current-main.sh" "$repository"
fi
live_system="$(readlink /run/current-system)"
NIX_CONFIG_CHECKOUT_ID="$checkout_id" "$repository/scripts/require-live-ancestor.sh" "$repository" ${replace_live:+"$replace_live"}
"$repository/scripts/require-passwordless-sudo.sh"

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
# With the check that keeps agents' temp files off the external volume: nothing
# else is sure to run it, and a stall of that volume stops every agent.
nix build --no-link --impure \
  "path:$switchSource#darwinConfigurations.${host}.system" \
  "path:$switchSource#checks.aarch64-darwin.agent-scratch"

echo "==> Activating $host"
# Both sudo hops must retain the same mode used to evaluate the generation.
# Homebrew's nested sudo is configured separately in modules/darwin/homebrew.nix.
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
if [[ -e /run/current-system/etc/nix-config/activation-guard ]]; then
  # The guard checks the pre-build generation under its own lock. Close fd 9
  # so a sudo front-end that outlives its command cannot stall rebuilds (#423).
  /usr/bin/sudo "$sudo_mode" \
    --preserve-env="$preserve" \
    /run/current-system/sw/bin/darwin-rebuild --expect-live "$live_system" switch --impure \
    --flake "path:${switchSource}#${host}" 9>&-
else
  # Until the guard is installed, keep fd 9 in sudo to exclude old rebuilds.
  /usr/bin/sudo "$sudo_mode" \
    --preserve-env="$preserve" \
    /run/current-system/sw/bin/darwin-rebuild switch --impure \
    --flake "path:${switchSource}#${host}"
fi

# ── Keep the 1Password copy of local.nix current, through Connect ───────────
title=$(nix_config_note_title "$machine")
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
if ! outcome=$("$note_bin" save "$vault" "$title" "$NIX_CONFIG_LOCAL"); then
  echo "ERROR: activation succeeded, but the local.nix backup in 1Password could not be saved through Connect (see above)." >&2
  exit 1
fi
echo "==> local.nix backup in 1Password: $outcome and verified"

# ── Check the macOS CI runners ─────────────────────────────────────────────
# Present on the Studio when local.nix declares githubRunners. The launchd supervisor
# keeps the declared count of single-job runners.
mac_check_bin=/run/current-system/sw/bin/nix-config-github-runners-check
if [[ -x "$mac_check_bin" ]]; then
  if ! "$mac_check_bin"; then
    echo "ERROR: activation succeeded, but the macOS runners have fewer JIT runners online or busy than declared (see above)." >&2
    exit 1
  fi
fi

# ── Check the Linux CI runners ─────────────────────────────────────────────
# Present on the Studio when local.nix declares ciRunnerVms. The launchd supervisors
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

# Unattended setup must fail when the 1Password copy of the Connect token is not the one
# in use: a new Mac is set up from that copy, so a replaced token that was never
# stored leaves the next setup with a token that may no longer work.
if ! "/etc/profiles/per-user/$(id -un)/bin/nix-config-connect-store-token" ids >/dev/null; then
  if [[ ${NIX_CONFIG_UNATTENDED:-} == 1 ]]; then
    echo "ERROR: the stored travel Connect token does not match this Mac." >&2
    exit 1
  fi
  echo "warning: the stored Connect token copy is not the token in use; run: nix-config-connect-store-token store" >&2
fi
