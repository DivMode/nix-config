#!/bin/bash
# One command for a new Mac, run from Terminal after Setup Assistant; the
# exact command is in docs/setup/new-mac.md. It passes
# --repository <HTTPS clone URL> and --host <name>.
#
# Installs Apple's Command Line Tools and Nix without prompts, clones or
# updates the repository on Data, then runs setup. The signed package
# installs this same script for launchd with --unattended. It reads the
# repository, the host and the Data volume rule from the Mac's managed
# enrollment settings, so one package serves every Mac and names none.
set -euo pipefail

REPO_URL=""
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

verify_data() {
  local info=$1 container=$2 uuid
  [[ $(plutil -extract MountPoint raw -o - "$info") == /Volumes/Data &&
     $(plutil -extract VolumeName raw -o - "$info") == Data &&
     $(plutil -extract FilesystemType raw -o - "$info") == apfs &&
     $(plutil -extract APFSContainerReference raw -o - "$info") == "$container" ]] \
    || fail "/Volumes/Data must be an APFS volume named Data in the boot container."
  uuid=$(plutil -extract VolumeUUID raw -expect string -o - "$info") || fail "Missing Data UUID."
  [[ $uuid =~ ^[[:xdigit:]-]{36}$ ]] || fail "Invalid Data UUID."
  if [[ -e $state/data.uuid ]]; then
    [[ $(<"$state/data.uuid") == "$uuid" ]] || fail "The Data volume UUID has changed."
  else
    printf '%s\n' "$uuid" > "$work/uuid"
    mv "$work/uuid" "$state/data.uuid"
  fi
}

# diskutil info takes a mount point (diskutil(8)); a stale folder fails it or
# reports another MountPoint. Internal rejects a boot-disk volume.
verify_external() {
  [[ $(plutil -extract MountPoint raw -o - "$1") == /Volumes/Data &&
     $(plutil -extract Internal raw -o - "$1") == false ]] \
    || fail "Waiting for the external Data drive at /Volumes/Data."
}

# DataVolume internal: an APFS volume on the boot container, created once.
# DataVolume external: a drive the owner attaches; never created here.
prepare_data() {
  local container
  if [[ $1 == external ]]; then
    [[ ! -L /Volumes/Data ]] || fail "Refusing symlink at /Volumes/Data."
    [[ -d /Volumes/Data ]] || fail "Waiting for the external Data drive at /Volumes/Data."
    diskutil info -plist /Volumes/Data > "$work/data.plist" \
      || fail "Waiting for the external Data drive at /Volumes/Data."
    verify_external "$work/data.plist"
  else
    container=$(diskutil info -plist / | plutil -extract APFSContainerReference raw -expect string -o - -) \
      || fail "Cannot read the boot APFS container."
    [[ $container =~ ^disk[0-9]+$ ]] || fail "Cannot identify the boot APFS container."
    [[ ! -L /Volumes/Data ]] || fail "Refusing symlink at /Volumes/Data."
    if [[ ! -e /Volumes/Data ]]; then
      [[ ! -e $state/data.uuid ]] || fail "Waiting for the original Data volume to mount."
      diskutil apfs list -plist "$container" > "$work/apfs.plist"
      allow_new_data "$work/apfs.plist"
      diskutil apfs addVolume "$container" APFS Data
    fi
    diskutil info -plist /Volumes/Data > "$work/data.plist"
    verify_data "$work/data.plist" "$container"
  fi
  [[ ! -L /Volumes/Data/Developer ]] || fail "Refusing symlink at /Volumes/Data/Developer."
  if [[ ! -e /Volumes/Data/Developer ]]; then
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
  /usr/bin/plutil -extract "$1" raw -expect string -o - "$2" \
    || fail "Waiting for the managed bootstrap preference $1."
}

valid_repository() {
  [[ $1 =~ ^https://[A-Za-z0-9.-]+/[A-Za-z0-9./_-]+$ ]]
}

managed_host() {
  local host
  host=$(managed Host "$1")
  [[ $host =~ ^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$ ]] || fail "Invalid managed Host setting."
  printf '%s' "$host"
}

managed_data_volume() {
  local volume
  volume=$(managed DataVolume "$1")
  [[ $volume == internal || $volume == external ]] || fail "Invalid managed DataVolume setting."
  printf '%s' "$volume"
}

managed_repository() {
  local repository
  repository=$(managed Repository "$1")
  valid_repository "$repository" || fail "Invalid managed Repository setting."
  printf '%s' "$repository"
}

# Shared with the Studio before publishing. Accept only origins, so a
# preference cannot alter the path, inject credentials or add curl options.
validate_endpoints() {
  local primary=$1 fallback=$2 origin authority label='[a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?'
  [[ $fallback == https://* ]] || fail "ConnectFallbackHost must be an HTTPS origin."
  for origin in "$primary" "$fallback"; do
    [[ $origin =~ ^https?://$label(\.$label)*(:[0-9]{1,5})?/?$ ]] || fail "Invalid Connect origin."
    authority=${origin%/}
    authority=${authority#*://}
    if [[ $authority == *:* ]]; then
      (( 10#${authority##*:} > 0 && 10#${authority##*:} <= 65535 )) || fail "Invalid Connect port."
    fi
  done
  [[ ${primary%/} != "${fallback%/}" ]] || fail "Connect requires a distinct fallback origin."
  if [[ $primary == http:* ]]; then
    local octet='(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])'
    local private="((10|127)\\.$octet|172\\.(1[6-9]|2[0-9]|3[01])|192\\.168)\\.$octet\\.$octet"
    [[ $primary =~ ^http://($private|localhost)(:[0-9]+)?/?$ ]] || fail "Connect requires HTTPS outside private networks."
  fi
}

access_token() {
  local response=$1 vault=$2 item=$3 count i label value=
  [[ $(/usr/bin/plutil -extract id raw -expect string -o - "$response") == "$item" &&
     $(/usr/bin/plutil -extract vault.id raw -expect string -o - "$response") == "$vault" ]] \
    || fail "Connect returned a different item or vault."
  count=$(/usr/bin/plutil -extract fields raw -expect array -o - "$response") || fail "Invalid Connect fields."
  for ((i=0; i<count; i++)); do
    label=$(/usr/bin/plutil -extract "fields.$i.label" raw -expect string -o - "$response") || continue
    [[ $label == access-token ]] || continue
    [[ -z $value ]] || fail "Duplicate access-token fields."
    value=$(/usr/bin/plutil -extract "fields.$i.value" raw -expect string -o - "$response") || fail "Missing token value."
    [[ $value =~ ^[a-zA-Z0-9._-]+$ ]] || fail "Invalid Connect token."
  done
  [[ -n $value ]] || fail "Missing access-token field."
  printf '%s' "$value"
}

prepare_enrollment() {
  local settings=$1 bootstrap
  endpoint=$(managed ConnectHost "$settings")
  fallback=$(managed ConnectFallbackHost "$settings")
  validate_endpoints "$endpoint" "$fallback"
  vault=$(managed VaultID "$settings")
  item=$(managed ItemID "$settings")
  bootstrap=$(managed BootstrapToken "$settings")
  client_id=$(managed ConnectFallbackClientId "$settings")
  client_secret=$(managed ConnectFallbackClientSecret "$settings")
  [[ $vault =~ ^[a-z0-9]{26}$ && $item =~ ^[a-z0-9]{26}$ && $bootstrap =~ ^[a-zA-Z0-9._-]+$ \
    && $client_id =~ ^[a-zA-Z0-9._-]+$ && $client_secret =~ ^[a-zA-Z0-9._-]+$ ]] \
    || fail "Invalid managed enrollment settings."
  printf 'Authorization: Bearer %s\nCF-Access-Client-Id: %s\nCF-Access-Client-Secret: %s\n' \
    "$bootstrap" "$client_id" "$client_secret" > "$work/header"
}

finish_enrollment() {
  local token
  token=$(access_token "$work/item" "$vault" "$item") || fail "Cannot read the managed Connect item."
  connect_reference="op://$vault/$item/access-token"
  {
    printf 'OP_CONNECT_HOST=%s\nOP_CONNECT_TOKEN=%s\nOP_CONNECT_PRIMARY_TUNNEL_ONLY=1\n' "$endpoint" "$token"
    printf 'OP_CONNECT_FALLBACK_HOST=%s\n' "$fallback"
    printf 'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_ID=%s\n' "$client_id"
    printf 'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_SECRET=%s\n' "$client_secret"
  } > "$work/connect"
}

enroll() {
  local endpoint fallback vault item client_id client_secret status
  prepare_enrollment "$settings"
  # The primary may route locally even with WARP active. Enroll exclusively
  # through Access over verified TLS. The enclosing umask makes both files 0600.
  status=$(/usr/bin/curl -q --proto '=https' --tlsv1.2 --silent --show-error --globoff --noproxy '*' --max-redirs 0 \
    --connect-timeout 5 --max-time 20 --max-filesize 2097152 --header "@$work/header" \
    --output "$work/item" --write-out '%{http_code}' "${fallback%/}/v1/vaults/$vault/items/$item") \
    || fail "Connect request failed."
  [[ $status == 200 ]] || fail "Connect returned HTTP $status."
  finish_enrollment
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
  [[ $EUID == 0 && $# == 0 ]] || fail "Expected root and no arguments."
  export PATH=/usr/bin:/bin:/usr/sbin:/sbin
  umask 077
  exec </dev/null >>/var/log/nix-config-bootstrap.log 2>&1
  chmod 0600 /var/log/nix-config-bootstrap.log
  package=/Library/Management/nix-config
  settings="/Library/Managed Preferences/org.nix-config.bootstrap.plist"
  state=/private/var/db/nix-config-bootstrap
  trap cleanup EXIT
  trap 'exit 1' INT TERM HUP
  if [[ ! -f $state/done ]]; then
    step "Managed setup $(date)"
    # The log is the only output; every other write waits for valid settings.
    host=$(managed_host "$settings")
    data_volume=$(managed_data_volume "$settings")
    repository=$(managed_repository "$settings")
    install -d -m 0700 "$state"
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
    prepare_data "$data_volume"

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
    as_user /bin/bash "$package/bootstrap.sh" --repository "$repository" --prepare
    # The flake decides which hosts exist; a Host it lacks never switches.
    present=$(as_user nix --extra-experimental-features 'nix-command flakes' eval --raw \
      "git+file://$TARGET#darwinConfigurations" --apply "c: if c ? \"$host\" then \"yes\" else \"no\"") \
      || fail "Cannot evaluate the repository's hosts yet."
    [[ $present == yes ]] || fail "The repository has no darwinConfigurations.$host."
    step "Managed enrollment settings"
    enroll
    [[ $(stat -f %Su /dev/console) == "$account" ]] || fail "Console user changed."
    as_user /usr/bin/env SETUP_CONNECT_REFERENCE="$connect_reference" /bin/bash "$TARGET/scripts/setup-mac.sh" --unattended --host "$host" < "$work/connect"
    cleanup
    trap - EXIT
    touch "$state/done"
    echo "Managed setup of $host complete."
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
if [[ ${1:-} == --repository ]]; then
  REPO_URL=${2:-}
  shift 2 || true
fi
valid_repository "$REPO_URL" \
  || fail "Pass --repository with the HTTPS clone URL, as in docs/setup/new-mac.md."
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
# Apps and Books can deliver Xcode before this package. If it is already
# the active toolchain, Git needs the same license step as xcode.nix now.
if [[ ${1:-} == --prepare && $(xcode-select -p) == /Applications/Xcode.app/Contents/Developer ]] \
  && ! /usr/bin/xcodebuild -license check >/dev/null 2>&1; then
  sudo -n /usr/bin/xcodebuild -license accept
fi

step "Nix (official multi-user installer)"
daemon_plist=/Library/LaunchDaemons/org.nixos.nix-daemon.plist
# An unmounted store hides the binary and can leave a dangling plist link.
# Only a fresh machine should enter the installer.
if [[ ! -e /nix && ! -L /nix && ! -e $daemon_plist && ! -L $daemon_plist ]]; then
  installer=$(mktemp)
  curl --proto '=https' --tlsv1.2 -fsSL https://nixos.org/nix/install -o "$installer"
  sh "$installer" --daemon --yes --no-channel-add
  rm -f "$installer"
fi
[[ $(/bin/df -P /nix | awk 'NR == 2 {print $NF}') == /nix ]] \
  || fail "Partial Nix install: the store volume is not mounted at /nix."
[[ -x /nix/var/nix/profiles/default/bin/nix ]] \
  || fail "Partial Nix install: /nix/var/nix/profiles/default/bin/nix is missing or not executable."
export PATH="/nix/var/nix/profiles/default/bin:$PATH"

daemon_answers() { nix --extra-experimental-features nix-command store info --store daemon; }
if ! daemon_answers; then
  [[ -f $daemon_plist ]] || fail "Partial Nix install: missing $daemon_plist."
  if /bin/launchctl print system/org.nixos.nix-daemon >/dev/null 2>&1; then
    fail "Partial Nix install: org.nixos.nix-daemon is loaded but did not answer."
  fi
  step "Loading the installed Nix daemon"
  sudo -n /bin/launchctl bootstrap system "$daemon_plist" \
    || fail "Partial Nix install: could not load $daemon_plist."
  daemon_answers || fail "Partial Nix install: org.nixos.nix-daemon did not answer after loading."
fi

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
