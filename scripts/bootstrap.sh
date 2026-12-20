#!/bin/bash
# One command for a new Mac, run from Terminal after Setup Assistant:
#
#   curl -fsSL https://raw.githubusercontent.com/DivMode/nix-config/main/scripts/bootstrap.sh | bash -s -- --host example-mac
#
# (--host travel-mac on the Mac mini; a Mac without nix-darwin must name it.)
#
# Installs Apple's Command Line Tools and Nix without prompts, clones or
# updates this repository on Data, then runs setup. The signed package
# installs this same script for launchd with --unattended --host travel-mac.
set -euo pipefail

REPO_URL="https://github.com/DivMode/nix-config.git"
TARGET="/Volumes/Data/Developer/nix-config"

fail() { printf '\nERROR: %s\n' "$1" >&2; exit 1; }
step() { printf '\n==> %s\n' "$1"; }

allow_new_data() {
  local inventory=$1 volumes i key name roles
  # Refuse a second Data on retry if the first exists but failed to mount.
  # The sealed system's paired Data-role volume is separate.
  volumes=$(plutil -extract Containers.0.Volumes raw -expect array -o - "$inventory") || fail "Cannot read the APFS inventory."
  [[ $volumes -gt 0 ]] || fail "The boot volume is missing from the APFS inventory."
  for ((i=0; i<volumes; i++)); do
    key="Containers.0.Volumes.$i"
    name=$(plutil -extract "$key.Name" raw -expect string -o - "$inventory") || fail "Cannot read APFS volume name."
    if [[ $name == Data ]]; then
      roles=$(plutil -extract "$key.Roles" json -expect array -o - "$inventory") || fail "Cannot read Data volume roles."
      [[ $roles == '["Data"]' ]] || fail "Data already exists but is not mounted at /Volumes/Data."
    fi
  done
}

travel_data() {
  local container
  if [[ ! -e /Volumes/Data && ! -L /Volumes/Data ]]; then
    container=$(diskutil info -plist / | plutil -extract APFSContainerReference raw -expect string -o - -)
    [[ $container =~ ^disk[0-9]+$ ]] || fail "Cannot identify the boot APFS container."
    diskutil apfs list -plist "$container" > "$work/apfs.plist"
    allow_new_data "$work/apfs.plist"
    diskutil apfs addVolume "$container" APFS Data
  fi
  [[ -d /Volumes/Data && ! -L /Volumes/Data && $(stat -f %d /Volumes/Data) != "$(stat -f %d /Volumes)" ]] \
    || fail "/Volumes/Data is not a mounted volume."
  if [[ ! -e /Volumes/Data/Developer && ! -L /Volumes/Data/Developer ]]; then
    install -d -m 0755 -o "$uid" -g staff /Volumes/Data/Developer
  fi
}

as_user() {
  # The login Keychain and launch agents need the GUI bootstrap namespace.
  ( umask 022; launchctl asuser "$uid" sudo -n -H -u "$account" /usr/bin/env \
    PATH="/nix/var/nix/profiles/default/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    GIT_TERMINAL_PROMPT=0 NONINTERACTIVE=1 "$@" )
}

managed() {
  plutil -extract "$1" raw -expect string -o - "/Library/Managed Preferences/org.nix-config.bootstrap.plist" \
    || fail "Waiting for the managed bootstrap preference $1."
}

enroll() {
  local endpoint vault item token
  endpoint=$(managed ConnectHost)
  vault=$(managed VaultID)
  item=$(managed ItemID)
  token=$(managed BootstrapToken)
  [[ $endpoint =~ ^https?://[^/[:space:]@?#]+/?$ && $vault =~ ^[a-z0-9]{26}$ && $item =~ ^[a-z0-9]{26}$ \
    && $token =~ ^[a-zA-Z0-9._-]+$ ]] || fail "Invalid managed enrollment settings."
  printf 'OP_CONNECT_HOST=%s\nOP_CONNECT_TOKEN=%s\n' "$endpoint" "$token" > "$work/bootstrap"
  unset token
  # Only the package's copy of the repository reader runs as root. Never
  # execute files from the user-writable checkout in the daemon.
  token=$(/usr/bin/python3 -I "$package/onepassword-connect-read.py" "$work/bootstrap" "op://$vault/$item/access-token")
  [[ $token =~ ^[a-zA-Z0-9._-]+$ ]] || fail "Invalid Connect token."
  printf 'OP_CONNECT_HOST=%s\nOP_CONNECT_TOKEN=%s\n' "$endpoint" "$token" > "$work/connect"
  unset token
}

cleanup() {
  local status=$?
  if [[ -n ${rule:-} ]]; then rm -f "$rule"; fi
  if [[ -n ${work:-} ]]; then rm -rf "$work"; fi
  if (( status != 0 )); then echo "Bootstrap failed (exit $status). launchd will retry." >&2; fi
}

require_console_account() {
  case "$1" in root|_mbsetupuser|loginwindow|'') fail "Waiting for first login." ;; esac
}

unattended() {
  [[ $EUID == 0 && $# == 2 && $1 == --host && $2 == travel-mac ]] || fail "Expected root and --host travel-mac."
  export PATH=/usr/bin:/bin:/usr/sbin:/sbin
  umask 077
  exec </dev/null >>/var/log/nix-config-bootstrap.log 2>&1
  chmod 0600 /var/log/nix-config-bootstrap.log
  package=/Library/Management/nix-config
  state=/private/var/db/nix-config-bootstrap
  install -d -m 0700 "$state"
  trap cleanup EXIT
  trap 'exit 1' INT TERM HUP
  if [[ ! -f $state/done ]]; then
    step "Travel setup $(date)"
    account=$(stat -f %Su /dev/console)
    require_console_account "$account"
    uid=$(id -u "$account")
    [[ $uid -ge 501 && " $(id -Gn "$account") " == *" admin "* ]] || fail "Waiting for the first administrator."
    if [[ -f $state/account ]]; then
      [[ $(<"$state/account") == "$uid:$account" ]] || fail "Waiting for the original console user."
    else
      echo "$uid:$account" > "$state/account"
    fi
    curl -fsS --max-time 20 -o /dev/null https://github.com/ || fail "Waiting for network."
    work=$(mktemp -d "$state/run.XXXXXXXX")
    travel_data

    # The official multi-user installer runs as the user and invokes sudo
    # itself. Give only that administrator the same rights as sudo.nix until
    # the first switch. A dot keeps the candidate out of sudoers.d until valid.
    candidate=$(mktemp /private/etc/sudoers.d/.nix-bootstrap.XXXXXXXX)
    rule=$candidate
    # A power cut can skip the trap. Bound the grant even then.
    expires=$(date -u -v+4H +%Y%m%d%H%M%SZ)
    printf '#%s ALL=(root) NOTAFTER=%s NOPASSWD:SETENV: ALL\n' "$uid" "$expires" > "$candidate"
    chmod 0440 "$candidate"
    visudo -cf "$candidate"
    destination=/private/etc/sudoers.d/nix-config-bootstrap
    if [[ -e $destination || -L $destination ]]; then
      if [[ -L $destination || ! -f $destination ]] || ! cmp -s "$state/sudoers" "$destination"; then
        fail "Unmanaged sudoers collision."
      fi
      rm -f "$destination"
    fi
    cp "$candidate" "$state/sudoers"
    mv -f "$candidate" "$destination"
    rule=$destination
    visudo -c
    as_user sudo -n -k /usr/bin/true
    as_user /bin/bash "$package/bootstrap.sh" --prepare
    step "Managed enrollment settings"
    enroll
    [[ $(stat -f %Su /dev/console) == "$account" ]] || fail "Console user changed."
    as_user /bin/bash "$TARGET/scripts/setup-mac.sh" --unattended "$@" < "$work/connect"
    cleanup
    trap - EXIT
    touch "$state/done"
    echo "Travel setup complete."
  fi
  launchctl bootout system/org.nix-config.bootstrap
}

# Sourcing exposes the read-only preflight checks to the package build.
if [[ -n ${BASH_SOURCE[0]:-} && ${BASH_SOURCE[0]:-} != "$0" ]]; then return 0; fi
[[ "$(uname -s)" == Darwin ]] || fail "This bootstrap is for macOS."
if [[ ${1:-} == --unattended ]]; then
  shift
  unattended "$@"
  exit 0
fi
[[ "$(id -u)" != 0 ]] || fail "Run this as your own user, not with sudo."
[[ -d /Volumes/Data ]] || fail "The external Data drive is not mounted at /Volumes/Data. Plug it in and rerun."

# Your Mac password, once: kept valid while this runs, so later steps
# (Command Line Tools, Nix, the first switch) do not stop to ask again.
if [[ ${1:-} != --prepare ]]; then
  echo "Your Mac password is needed once, to install system software."
  sudo -v </dev/tty
  ( while true; do sudo -n true; sleep 50; kill -0 "$$" 2>/dev/null || exit; done ) 2>/dev/null &
fi

step "Apple Command Line Tools"
if xcode-select -p >/dev/null 2>&1; then
  echo "already installed"
else
  # The same unattended path Homebrew's installer uses: this marker makes
  # softwareupdate list the Command Line Tools package.
  marker=/tmp/.com.apple.dt.CommandLineTools.installondemand.in-progress
  touch "$marker"
  label=$(softwareupdate -l \
    | sed -n 's/^[* ]*Label: \(Command Line Tools for Xcode.*\)$/\1/p' | sort -V | tail -n 1)
  [[ -n "$label" ]] || { rm -f "$marker"; fail "softwareupdate offers no Command Line Tools; run 'xcode-select --install' and rerun."; }
  sudo -n softwareupdate -i "$label" --verbose
  rm -f "$marker"
  xcode-select -p >/dev/null 2>&1 || fail "Command Line Tools did not install."
fi

step "Nix (official multi-user installer)"
if [[ -x /nix/var/nix/profiles/default/bin/nix ]]; then
  echo "already installed"
else
  installer=$(mktemp)
  curl --proto '=https' --tlsv1.2 -fsSL https://nixos.org/nix/install -o "$installer"
  sh "$installer" --daemon --yes --no-channel-add
  rm -f "$installer"
  [[ -x /nix/var/nix/profiles/default/bin/nix ]] || fail "Nix did not install."
fi
export PATH="/nix/var/nix/profiles/default/bin:$PATH"

step "nix-config on the Data drive"
if [[ -d "$TARGET/.git" ]]; then
  # Resume from main or an already-merged fix branch; never discard local work.
  [[ -z "$(git -C "$TARGET" status --porcelain --untracked-files=no)" ]] \
    || fail "$TARGET has uncommitted changes. Commit or stash them, then rerun."
  # Over HTTPS: the Connect-backed SSH transport is not configured yet.
  git -C "$TARGET" fetch "$REPO_URL" main
  remote_main=$(git -C "$TARGET" rev-parse FETCH_HEAD)
  git -C "$TARGET" merge-base --is-ancestor HEAD "$remote_main" \
    || fail "$TARGET has local commits not on GitHub's main. Push or move them to a branch, then rerun."
  branch=$(git -C "$TARGET" rev-parse --abbrev-ref HEAD)
  if [[ "$branch" != main ]]; then
    if git -C "$TARGET" show-ref --verify --quiet refs/heads/main; then
      git -C "$TARGET" merge-base --is-ancestor main "$remote_main" \
        || fail "$TARGET has unmerged commits on its local main; leaving them untouched."
      git -C "$TARGET" checkout main
    else
      git -C "$TARGET" checkout -b main "$remote_main"
    fi
  fi
  git -C "$TARGET" merge --ff-only "$remote_main"
  [[ "$(git -C "$TARGET" rev-parse HEAD)" == "$remote_main" ]] \
    || fail "$TARGET is not at GitHub's main after updating."
else
  mkdir -p "$(dirname "$TARGET")"
  git clone "$REPO_URL" "$TARGET"
fi

[[ ${1:-} != --prepare ]] || exit 0
step "Setup wizard"
# stdin is this piped script; the wizard needs the terminal for its prompts.
exec "$TARGET/scripts/setup-mac.sh" "$@" </dev/tty
