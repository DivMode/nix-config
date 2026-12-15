# shellcheck shell=bash
#
# Sourced by rebuild.sh and update.sh (nixup): take the machine-wide
# nix-config rebuild lock, so two sessions cannot interleave a checkout's
# changes, its build and its activation (#345).
#
# The lock is held on descriptor 9 of the sourcing script, which its children
# inherit (nix, the Connect and check helpers): it stays held until the last of
# them exits. Once the system's darwin-rebuild has its own activation guard,
# rebuild.sh closes the descriptor for sudo so a lingering front-end cannot
# hold this lock (#423). lockf's fd form takes it without a wrapping process. The
# lock is per user, because the build runs unprivileged and every agent
# session runs as the owner. NIX_CONFIG_REBUILD_LOCKED tells a rebuild.sh that
# nixup starts that it already holds the inherited lock.

if [[ "${NIX_CONFIG_REBUILD_LOCKED:-}" != 1 ]]; then
  rebuild_lock_file="$HOME/Library/Caches/nix-config-rebuild.lock"
  mkdir -p "${rebuild_lock_file%/*}"
  exec 9>>"$rebuild_lock_file"
  if ! /usr/bin/lockf -s -t 0 9; then
    printf '==> Waiting for another nix-config rebuild to finish\n' >&2
    /usr/bin/lockf -s 9
  fi
  # Wait out a surviving activation before the checks. The guard detects
  # later races when it takes the lock and checks the live generation.
  activation_guard=/run/current-system/etc/nix-config/activation-guard
  if [[ -e "$activation_guard" ]]; then
    activation_lock_file=$(<"$activation_guard")
    if [[ -e "$activation_lock_file" ]]; then
      # The guard owns this file as root. flock only needs read access.
      exec 8<"$activation_lock_file"
      if ! /usr/bin/lockf -s -t 0 8; then
        printf '==> Waiting for a nix-config activation still running from an interrupted rebuild\n' >&2
        /usr/bin/lockf -s 8
      fi
      exec 8<&-
    fi
  fi
  export NIX_CONFIG_REBUILD_LOCKED=1
fi

# Ordinary edits and branch switches do not take the rebuild lock. Check
# after network operations and immediately before switching generations.
deckFile=modules/home/baredeck.toml
deliveryReady() {
  local changes remote
  local excludes=(':(exclude)flake.lock' ":(exclude)$deckFile")
  remote=$(git ls-remote --exit-code origin refs/heads/main | cut -f1) || return 1
  changes=$(git status --porcelain --untracked-files=all -- . "${excludes[@]}") || return 1
  [[ "$remote" == "$BAREDECK_BASE" && "$(git rev-parse main)" == "$remote" ]] &&
    [[ -f "$deckFile" && ! -L "$deckFile" ]] &&
    git diff --quiet main HEAD -- . "${excludes[@]}" &&
    git diff --quiet --cached -- . ":(exclude)$deckFile" &&
    { git diff --quiet --cached -- "$deckFile" || git diff --quiet -- "$deckFile"; } &&
    [[ -z "$changes" && "$(git branch --show-current)" == "$BAREDECK_BRANCH" ]]
}
