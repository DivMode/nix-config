#!/bin/bash
# One command for a new Mac, run from Terminal after Setup Assistant; the
# exact command is in docs/setup/new-mac.md. It passes
# --repository <HTTPS clone URL> and --host <name>.
#
# Installs Apple's Command Line Tools and Nix without prompts, clones or
# updates the repository on Data, then runs setup. The signed installer
# also uses this script for the travel Mac's first unattended activation,
# which begins on Apple's first screens, before anybody has an account.
set -euo pipefail

REPO_URL=""
TARGET="/Volumes/Data/Developer/nix-config"
package=/Library/Management/nix-config
state=/private/var/db/nix-config-bootstrap
log=/var/log/nix-config-bootstrap.log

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
    install -d -m 0755 -o root -g wheel /Volumes/Data/Developer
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
  [[ $host == travel-mac ]] || fail "Expected the travel Mac's device settings."
  printf '%s' "$host"
}

managed_data_volume() {
  local volume
  volume=$(managed DataVolume "$1")
  [[ $volume == internal ]] || fail "Expected an internal Data volume."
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
  local settings=$1
  endpoint=$(managed ConnectHost "$settings")
  fallback=$(managed ConnectFallbackHost "$settings")
  validate_endpoints "$endpoint" "$fallback"
  vault=$(managed VaultID "$settings")
  item=$(managed ItemID "$settings")
  connect_reference="op://$vault/$item/access-token"
  travel_token=$(managed TravelToken "$settings")
  client_id=$(managed ConnectFallbackClientId "$settings")
  client_secret=$(managed ConnectFallbackClientSecret "$settings")
  [[ $vault =~ ^[a-z0-9]{26}$ && $item =~ ^[a-z0-9]{26}$ && $travel_token =~ ^[a-zA-Z0-9._-]+$ \
    && $client_id =~ ^[a-zA-Z0-9._-]+$ && $client_secret =~ ^[a-zA-Z0-9._-]+$ ]] \
    || fail "Invalid managed enrollment settings."
  printf 'Authorization: Bearer %s\nCF-Access-Client-Id: %s\nCF-Access-Client-Secret: %s\n' \
    "$travel_token" "$client_id" "$client_secret" > "$work/header"
}

finish_enrollment() {
  local token
  token=$(access_token "$work/item" "$vault" "$item") || fail "Cannot read the managed Connect item."
  # Prove the staged credential still matches. Never adopt a replacement
  # that has not passed the Studio's checks and arrived through Apple.
  [[ $token == "$travel_token" ]] || fail "The travel credential changed after setup settings were issued."
  {
    printf 'OP_CONNECT_HOST=%s\nOP_CONNECT_TOKEN=%s\nOP_CONNECT_PRIMARY_TUNNEL_ONLY=1\n' "$endpoint" "$travel_token"
    printf 'OP_CONNECT_FALLBACK_HOST=%s\n' "$fallback"
    printf 'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_ID=%s\n' "$client_id"
    printf 'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_SECRET=%s\n' "$client_secret"
  } > "$work/connect"
}

managed_file() {
  [[ -f $1 && ! -L $1 && $(stat -f %u "$1") == "$EUID" &&
     $(stat -f %Lp "$1") =~ ^[46][04][04]$ ]]
}

# Package, setup preferences and privacy settings can arrive in any order.
settings_ready() {
  local source=$1 privacy=$2
  if [[ -e $source || -L $source ]]; then
    managed_file "$source" || fail "Unsafe managed setup settings."
    /usr/bin/plutil -extract TravelToken raw -expect string -o - "$source" >/dev/null 2>&1 || return 1
  else
    [[ -f $state/settings ]] || return 1
  fi
  [[ -e $privacy || -L $privacy ]] || return 1
  managed_file "$privacy" || fail "Unsafe managed privacy settings."
  /usr/bin/plutil -extract LauncherRequirement raw -expect string -o - "$privacy" >/dev/null 2>&1 &&
    /usr/bin/plutil -extract ExpectedLogin raw -expect string -o - "$privacy" >/dev/null 2>&1
}

# A step the setup window shows, and when it began: the window can open later.
# The other time is for whoever reads the log.
mark() {
  date "+@setup at %s%n@setup $1%nStarted at %H:%M:%S"
}

# Turn the screen dark now, for whoever has it. A written setting counts only from
# the next login (../modules/darwin/macos-defaults.nix), and the travel Mac stayed
# light through its setup on 2026-12-23. A new account starts with the look that
# Apple's setup has, so this also runs before there is one. System Settings makes
# the same call, SkyLight's, which needs no permission (macOS 27.3.1, a test Mac).
go_dark() {
  local id
  id=$(stat -f %u /dev/console) || return 0
  launchctl asuser "$id" sudo -n -H -u "#$id" /usr/bin/osascript -l JavaScript -e '
    ObjC.import("AppKit")
    ObjC.bindFunction("SLSSetAppearanceThemeLegacy", ["void", ["bool"]])
    $.SLSSetAppearanceThemeLegacy(true)' >/dev/null \
    || echo "This Mac turns dark at its next login." >&2
}

# Once somebody is at the desktop, remember who and open the setup window. Apple's
# last screens already run as that person, and the window would cover them.
see_login() {
  local id name
  [[ -z ${uid:-} ]] || return 0
  id=$(stat -f %u /dev/console) || return 1
  [[ $id -ge 501 ]] || return 1
  pgrep -u "$id" -x Dock >/dev/null || return 1
  if pgrep -u "$id" -x "Setup Assistant" >/dev/null; then return 1; fi
  name=$(id -un "$id") || return 1
  [[ " $(id -Gn "$name") " == *" admin "* ]] || return 1
  if [[ -f $state/account ]]; then
    [[ $(<"$state/account") == "$id:$name" ]] || return 1
  else
    echo "$id:$name" > "$state/account"
  fi
  uid=$id account=$name
  go_dark
  # Registration can fail during installation before the first login.
  if ! progress_state running || ! ensure_setup_job org.nix-config.bootstrap.progress ||
    ! launchctl kickstart system/org.nix-config.bootstrap.progress; then
    echo "Setup window unavailable. Continuing setup." >&2
  fi
}

wait_for_settings() {
  local source=$1 privacy=$2 root=$3
  if ! settings_ready "$source" "$privacy"; then
    echo '@setup waiting'
    while true; do
      sleep 1
      see_login || true
      # Manual recovery can finish even if Apple never sends the settings.
      setup_owned "$root" || return 1
      [[ -z ${uid:-} || $(stat -f %u "$root/dev/console") == "$uid" ]] || fail "Console user changed."
      if settings_ready "$source" "$privacy"; then break; fi
    done
  fi
  echo '@setup preparing'
}

# Prefer corrections from Apple on each attempt. Only fall back to the
# private, validated copy while the preference file is absent.
read_settings() {
  local source=$1 settings=$state/settings
  if [[ -e $source || -L $source || ! -f $settings ]]; then
    managed_file "$source" || fail "Waiting for device settings."
    install -m 0600 "$source" "$work/settings"
    settings=$work/settings
  fi
  host=$(managed_host "$settings") || return 1
  data_volume=$(managed_data_volume "$settings") || return 1
  repository=$(managed_repository "$settings") || return 1
  prepare_enrollment "$settings"
  if [[ $settings == "$work/settings" ]]; then mv "$settings" "$state/settings"; fi
}

enroll() {
  local status
  # The primary may route locally even with WARP active. Enroll exclusively
  # through Access over verified TLS. The enclosing umask makes both files 0600.
  status=$(/usr/bin/curl -q --proto '=https' --tlsv1.2 --silent --show-error --globoff --noproxy '*' --max-redirs 0 \
    --connect-timeout 5 --max-time 20 --max-filesize 2097152 --header "@$work/header" \
    --output "$work/item" --write-out '%{http_code}' "${fallback%/}/v1/vaults/$vault/items/$item") \
    || fail "Connect request failed."
  [[ $status == 200 ]] || fail "Connect returned HTTP $status."
  finish_enrollment
  rm -f "$work/header" "$work/item"
}

# For the setup window, when what failed printed no reason itself. The text is
# this script's source, never a value.
# blame STATUS COMMAND
blame() {
  if (( $1 != 0 )); then
    date '+@setup at %s'
    echo "@setup failed ${2%%$'\n'*}"
  fi
}

cleanup() {
  local status=$?
  if (( status != 0 )); then
    blame "$status" "$1"
    if [[ -n ${uid:-} ]]; then progress_state failed || true; fi
    echo "Bootstrap failed (exit $status). launchd will retry." >&2
  fi
  if [[ -n ${rule:-} ]]; then rm -f "$rule"; fi
  if [[ -n ${work:-} ]]; then rm -rf "$work"; fi
}

check_login() {
  local actual=$1 expected=$2
  if [[ $actual != "$expected" ]]; then
    printf "This Mac's login is named \"%s\", but the setup expects \"%s\". Erase the Mac and create the login with the expected name." \
      "$actual" "$expected" > "$state/wrong-login.new"
    mv "$state/wrong-login.new" "$state/wrong-login"
  fi
}

# Deliver private text as one argument in the console session, outside
# sudo's recorded command, the bootstrap log and the setup window.
show_setup_message() {
  local timeout=
  if [[ ${3:-} == skip ]]; then timeout=' giving up after 60'; fi
  printf '%s\0' "$2" | /bin/launchctl asuser "$1" /usr/bin/sudo -n -H -u "#$1" -- \
    /usr/bin/xargs -0 /usr/bin/osascript -e 'on run argv' \
      -e 'display dialog (item 1 of argv) with title "Setup Your Mac" buttons {"OK"} default button "OK"'"$timeout" \
      -e 'end run' >/dev/null 2>&1
}

# A full marker means the original administrator has not yet acknowledged
# the message. An empty marker still stops setup, including after a reboot.
show_login_correction() {
  local console
  console=$(stat -f '%u:%Su' /dev/console) || return 0
  [[ $console == "$(<"$state/account")" ]] || return 0
  if show_setup_message "${console%%:*}" "$(<"$state/wrong-login")"; then
    : > "$state/wrong-login"
  fi
}

# A first switch can succeed before the rest of setup fails. The private
# claim alone cannot distinguish a later manual install of the same host.
# Require the unattended generation marker on disk and in any live system.
can_bootstrap() {
  local system=$1 installed=$2 claim=$3 requested=travel-mac live marker
  if [[ -e $claim || -L $claim ]]; then
    [[ -f $claim && ! -L $claim && $(<"$claim") == "$requested" ]] || return 1
  fi
  if [[ -e $system || -L $system || -e $installed || -L $installed ]]; then
    [[ -f $claim && -f $installed && $(<"$installed") == "$requested" ]] || return 1
    marker=$(dirname "$installed")/unattended
    [[ -f $marker && $(<"$marker") == "$requested" ]] || return 1
    if [[ -e $system || -L $system ]]; then
      live=$system/etc/nix-config/host
      [[ -f $live && $(<"$live") == "$requested" ]] || return 1
      marker=$system/etc/nix-config/unattended
      [[ -f $marker && $(<"$marker") == "$requested" ]] || return 1
    fi
  fi
  return 0
}

setup_owned() {
  [[ ! -e $state/done && ! -L $state/done && ! -e $state/wrong-login ]] &&
    can_bootstrap "$1/run/current-system" "$1/etc/nix-config/host" "$state/host"
}

trusted_state() {
  [[ $EUID == 0 && ! -L $state ]] || return 1
  if [[ -e $state && ( ! -d $state || $(stat -f '%u:%Lp' "$state") != 0:700 ) ]]; then return 1; fi
}

eligible() {
  skip_reason="Setup was skipped because the installation state is unavailable."
  trusted_state || return 1
  skip_reason="This Mac is already configured. Setup was skipped."
  setup_owned "" || return 1
  skip_reason="This Mac uses an Intel processor. The setup supports Apple silicon Macs only."
  apple_silicon "$(/usr/sbin/sysctl -in hw.optional.arm64)" || return 1
  skip_reason=""
}

apple_silicon() {
  [[ $1 == 1 ]]
}

secure_directory() {
  [[ -d $1 && ! -L $1 && $(stat -f '%u:%Lp' "$1") =~ ^0:7[05][05]$ ]] || fail "Unsafe setup directory."
}

ensure_setup_job() {
  launchctl print "system/$1" >/dev/null 2>&1 ||
    launchctl bootstrap system "/Library/LaunchDaemons/$1.plist"
}

# launchctl returns while the job's running attempt is still exiting, and
# launchd refuses the same label until it has. It kills the attempt after
# 5 seconds (launchctl print, exit timeout).
stop_setup_job() {
  local i
  for ((i=0; i<30; i++)); do
    launchctl print "system/$1" >/dev/null 2>&1 || return 0
    launchctl bootout "system/$1" 2>/dev/null || true
    sleep 1
  done
  fail "$1 did not stop."
}

# The official installer writes the daemon's plist last, after the profile.
# With neither, no install has finished here. Running it again repairs what an
# interrupted one left: it rewrites /etc/synthetic.conf and reuses its own
# unencrypted volume (cure_artifacts and create-darwin-volume.sh, Nix 2.36.1).
# With either, an unmounted store can hide the rest. Leave that for repair.
nix_unfinished() {
  local root=$1 plist
  plist=$root/Library/LaunchDaemons/org.nixos.nix-daemon.plist
  [[ ! -e $plist && ! -L $plist &&
     ! -e $root/nix/var/nix/profiles/default && ! -L $root/nix/var/nix/profiles/default ]]
}

# The reader can follow the existing private log, but the outcome comes
# only from root. Never pipe setup through the UI or wait for dismissal.
# Released readers need these five fields: keep them on main. The offset is
# for the ones before 1.1.6, which do not read the whole log.
progress_state() {
  printf '%s %s %s %s %s\n' "$uid" "$offset" "$started" "$1" "$$" > "$state/progress.new" &&
    mv -f "$state/progress.new" "$state/progress"
}

# get_main REPOSITORY FILE OUTPUT
get_main() {
  curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL --max-time 15 \
    -o "$3" "${1%.git}/raw/main/$2" && [[ -s $3 ]]
}

# Start over in main's copy of this script, so that a fix reaches a Mac without
# a new signed package. On 2026-12-22 UTC the travel Mac's retries all stopped
# at a check in the installed copy. Setup already runs main's code as root.
# Without the settings, GitHub or a script that parses, this copy continues.
# The installed copy is never replaced: each attempt starts in it and fetches
# again, so a bad main heals with its next merge.
# The setup window's page comes along. The window checks it and has its own, so
# setup goes on without it. An unchanged page keeps its file, because the
# reader opens a new window for a new one.
run_main_copy() {
  local settings=$1 current=$package/bootstrap-main.sh repository
  [[ -z ${SETUP_STARTED:-} ]] || return 0
  [[ -e $settings ]] || settings=$state/settings
  managed_file "$settings" || return 0
  repository=$(managed_repository "$settings") || return 0
  if ! get_main "$repository" scripts/bootstrap.sh "$work/bootstrap.sh" ||
    ! bash -n "$work/bootstrap.sh"; then
    echo "Cannot get main's setup script. Continuing with the installed one." >&2
    return 0
  fi
  if ! get_main "$repository" bootstrap/progress/src/bin/setup-window/page.html "$work/window.html" ||
    ! install -C -m 0644 -o root -g wheel "$work/window.html" "$package/setup-window.html"; then
    echo "Cannot get main's setup window. Continuing with the one here." >&2
  fi
  install -m 0644 -o root -g wheel "$work/bootstrap.sh" "$current"
  exec /usr/bin/env SETUP_STARTED="$started" /bin/bash "$current" --unattended
}

# Everything that belongs to the Mac and not to a person: Apple's tools, Nix, the
# checkout, the private settings and the finished system. As root and in the
# background, so that it runs while somebody is still on Apple's screens.
prepare_mac() {
  local present
  # As in setup-mac.sh: after an unset variable this trap sees status 0, and
  # only the last line makes this a success.
  prepared=
  trap 'status=$? last=$BASH_COMMAND; [[ -n $prepared || $status != 0 ]] || status=1; blame $status "$last"; exit $status' EXIT
  export HOME=/var/root PATH="/nix/var/nix/profiles/default/bin:$PATH"
  prepare_data "$data_volume"
  # An earlier try can have handed it over, and Git refuses another's checkout.
  if [[ -d $TARGET && ! -L $TARGET ]]; then chown -R root:wheel "$TARGET"; fi
  # Not in ( ), which bash does not name as the command that failed.
  umask 022
  /bin/bash "$0" --repository "$repository" --prepare
  umask 077
  # The flake decides which hosts exist; a Host it lacks never switches.
  # This also downloads most of Nix's catalog, so the window needs to hear of it.
  present=$(nix --extra-experimental-features 'nix-command flakes' --log-format internal-json eval --raw \
    "git+file://$TARGET#darwinConfigurations" --apply "c: if c ? \"$host\" then \"yes\" else \"no\"") \
    || fail "Cannot evaluate the repository's hosts yet."
  [[ $present == yes ]] || fail "The repository has no darwinConfigurations.$host."
  mark enrollment
  step "Managed enrollment settings"
  enroll
  eligible || fail "Configured host changed."
  # A try that got to its last steps leaves GitHub's SSH address, for which root
  # has no key.
  git -C "$TARGET" remote set-url origin "$repository"
  umask 022
  /usr/bin/env SETUP_CONNECT_REFERENCE="$connect_reference" \
    /bin/bash "$TARGET/scripts/setup-mac.sh" --before-login "$login" --host "$host" < "$work/connect"
  prepared=1
}

unattended() {
  local endpoint fallback vault item travel_token client_id client_secret connect_reference
  local uid='' account='' login preparing
  [[ $EUID == 0 && $# == 0 ]] || fail "Expected root and no arguments."
  export PATH=/usr/bin:/bin:/usr/sbin:/sbin
  umask 077
  # If the login session was unavailable, retry only the local message.
  if trusted_state && [[ -s $state/wrong-login && ! -e $state/done ]] &&
    can_bootstrap /run/current-system /etc/nix-config/host "$state/host"; then
    show_login_correction
    return 0
  fi
  # Unload only this job, including on later boots with a completion
  # marker. The separate progress job stays alive for the Done button.
  if ! eligible; then
    exec /bin/launchctl bootout system/org.nix-config.bootstrap
  fi
  if [[ ! -f $state/done ]]; then
    started=${SETUP_STARTED:-$(date +%s)}
    exec </dev/null >>"$log" 2>&1
    # The administrator reads it to diagnose a failed attempt, like
    # /var/log/system.log. Setup writes no credential to it.
    chown root:admin "$log"
    chmod 0640 "$log"
    trap 'cleanup "$BASH_COMMAND"' EXIT
    trap 'exit 1' INT TERM HUP
    # Nobody touches the Mac meanwhile. The profile keeps it awake, but turns its
    # screen off after half an hour (../modules/darwin/mdm/privacy.nix), and that
    # looks like a Mac that stopped. In ( ), because the window lists what setup
    # itself started, and this is no work.
    (caffeinate -d -w $$ &)
    offset=$(stat -f %z "$log")
    if [[ -z ${SETUP_STARTED:-} ]]; then echo "@setup try $started"; fi
    step "First setup $(date)"
    install -d -m 0700 "$state"
    # launchd runs one attempt at a time. Reuse this private directory after
    # a power loss so successful cleanup also removes interrupted writes.
    work=$state/run
    install -d -m 0700 "$work"
    local preferences="/Library/Managed Preferences/org.nix-config.bootstrap.plist"
    local privacy="/Library/Managed Preferences/org.nix-config.agent-launcher.privacy.plist"
    # Before anything that can fail for a reason main could fix.
    run_main_copy "$preferences"
    go_dark
    see_login || true
    if ! wait_for_settings "$preferences" "$privacy" "" ||
      ! eligible; then
      if [[ -n $uid ]]; then progress_state stopped; fi
      return 0
    fi
    # The first attempt can start before Apple delivers the settings.
    run_main_copy "$preferences"
    read_settings "$preferences"
    # Not at the login, when macOS writes these files again. In a test Mac on
    # 2026-12-23 they were gone at that moment.
    login=$(managed ExpectedLogin "$privacy")
    [[ -n $login ]] || fail "Missing configured login."
    curl -fsS --max-time 20 -o /dev/null https://github.com/ || fail "Waiting for network."
    prepare_mac &
    preparing=$!
    until see_login; do
      if [[ -n $preparing ]] && ! kill -0 "$preparing" 2>/dev/null; then
        wait "$preparing" || exit 1
        preparing=
        # The time until somebody logs in is not setup's.
        mark paused
      fi
      # From this the window later knows how long each thing took.
      if [[ -n $preparing ]]; then date '+@setup at %s'; fi
      setup_owned "" || fail "This Mac was set up by hand."
      sleep 1
    done
    check_login "$account" "$login"
    if [[ -s $state/wrong-login ]]; then
      progress_state stopped
      echo "Login mismatch. Automatic setup stopped."
      show_login_correction
      return 0
    fi
    if [[ -n $preparing ]]; then wait "$preparing" || exit 1; fi

    # The rest is this person's.
    chown "$uid:staff" /Volumes/Data/Developer
    chown -R "$uid:staff" "$TARGET"
    # setup-mac.sh and Homebrew run as the user and invoke sudo themselves.
    # Give only that administrator the same rights as sudo.nix until the first
    # switch. A dot keeps the candidate out of sudoers.d until valid.
    candidate=$(mktemp /private/etc/sudoers.d/.nix-bootstrap.XXXXXXXX)
    rule=$candidate
    # A power cut can skip the trap. Bound the grant even then.
    expires=$(date -u -v+4H +%Y%m%d%H%M%SZ)
    printf '#%s ALL=(root) NOTAFTER=%s NOPASSWD:SETENV: ALL\n' "$uid" "$expires" > "$candidate"
    chmod 0440 "$candidate"
    # Check this rule only. visudo -c also demands mode 0440 of every other
    # rule, and nix-darwin's is a link to a 0444 store file, which sudo accepts.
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
    as_user sudo -n -k /usr/bin/true
    [[ $(stat -f %Su /dev/console) == "$account" ]] || fail "Console user changed."
    eligible || fail "Configured host changed."
    echo "$host" > "$work/host"
    mv "$work/host" "$state/host"
    as_user /usr/bin/env SETUP_CONNECT_REFERENCE="$connect_reference" /bin/bash "$TARGET/scripts/setup-mac.sh" --unattended --host "$host" < "$work/connect"
    cleanup
    rm -f "$state/settings"
    touch "$state/done"
    trap - EXIT
    echo "Managed setup of $host complete."
  fi
  exec /bin/launchctl bootout system/org.nix-config.bootstrap
}

# Sourcing exposes the read-only preflight checks to the package build.
if [[ -n ${BASH_SOURCE[0]:-} && ${BASH_SOURCE[0]:-} != "$0" ]]; then return 0; fi
[[ "$(uname -s)" == Darwin ]] || fail "This bootstrap is for macOS."
if [[ ${1:-} == --check ]]; then
  eligible
  exit 0
fi
if [[ ${1:-} == --progress ]]; then
  eligible || exit 0
  exec "$package/bootstrap-progress" "$state" "$log" \
    "$package/Setup Your Mac.app/Contents/MacOS/setup-window" "$package/setup-window.html" "$2"
fi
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
[[ "$(id -u)" != 0 || ${1:-} == --prepare || ${1:-} == --install-nix ]] \
  || fail "Run this as your own user, not with sudo."
[[ -d /Volumes/Data ]] || fail "The external Data drive is not mounted at /Volumes/Data. Plug it in and rerun."

# Your Mac password, once: kept valid while this runs, so later steps
# (Command Line Tools, Nix, the first switch) do not stop to ask again.
if [[ ${1:-} != --prepare && ${1:-} != --install-nix ]]; then
  echo "Your Mac password is needed once, to install system software."
  sudo -v </dev/tty
  ( while true; do sudo -n true; sleep 50; kill -0 "$$" 2>/dev/null || exit; done ) 2>/dev/null &
fi

install_tools() {
  step "Apple Command Line Tools"
  if xcode-select -p >/dev/null 2>&1; then
    echo "already installed"
  else
    # The same unattended path Homebrew's installer uses: this marker makes
    # softwareupdate list the Command Line Tools package.
    marker=/tmp/.com.apple.dt.CommandLineTools.installondemand.in-progress
    touch "$marker"
    echo "Asking Apple for the newest version"
    # A Mac that has just started can get an empty list. Seen on a test Mac on
    # 2026-12-23, a minute after its start; 30 seconds later the list was full.
    for try in {1..12}; do
      label=$(softwareupdate -l \
        | sed -n 's/^[* ]*Label: \(Command Line Tools for Xcode.*\)$/\1/p' | sort -V | tail -n 1)
      [[ -z "$label" && $try -lt 12 ]] || break
      echo "Apple's list is still empty. Asking again in 10 seconds"
      sleep 10
    done
    [[ -n "$label" ]] || { rm -f "$marker"; fail "softwareupdate offers no Command Line Tools; run 'xcode-select --install' and rerun."; }
    # Apple's program is silent while it downloads and while it installs, minutes
    # each, also with --verbose in a terminal (macOS 27.3.1, 2026-12-23). So say
    # how much it has written.
    places=(/Library/Updates /private/var/folders/zz /Library/Developer
      /Library/Apple/System/Library/InstallerSandboxes)
    written() { { du -skc "${places[@]}" 2>/dev/null || true; } | awk 'END { print int($1 / 1024) }'; }
    before=$(written)
    (
      said=0
      while sleep 5 && kill -0 $$ 2>/dev/null; do
        size=$(($(written) - before))
        [[ $size -le 0 || $size == "$said" ]] || echo "$size MB written so far"
        said=$size
      done
    ) &
    reporter=$!
    disown
    sudo -n softwareupdate -i "$label" --verbose
    kill "$reporter"
    rm -f "$marker"
    xcode-select -p >/dev/null 2>&1 || fail "Command Line Tools did not install."
  fi
  # Until somebody chooses, macOS uses Xcode as soon as Apple delivers it, and
  # git, python3 and Homebrew then refuse to run before its license is accepted.
  # That stopped a try of the travel Mac on 2026-12-22 (seen in its window, not
  # its log). So choose these tools: xcode.nix switches to Xcode by itself.
  if [[ $(xcode-select -p) == /Library/Developer/CommandLineTools ]]; then
    sudo -n xcode-select --switch /Library/Developer/CommandLineTools
  fi
}

# Apps and Books can deliver Xcode before this package. If it is already
# the active toolchain, Git needs the same license step as xcode.nix now.
accept_xcode() {
  if [[ $(xcode-select -p) == /Applications/Xcode.app/Contents/Developer ]] \
    && ! /usr/bin/xcodebuild -license check >/dev/null 2>&1; then
    sudo -n /usr/bin/xcodebuild -license accept
  fi
}

update_clone() {
  step "nix-config on the Data drive"
  if [[ -d "$TARGET/.git" ]]; then
    # Resume from main or an already-merged fix branch; never discard local work.
    [[ -z "$(git -C "$TARGET" status --porcelain --untracked-files=no)" ]] \
      || fail "$TARGET has uncommitted changes. Commit or stash them, then rerun."
    # Over HTTPS: the Connect-backed SSH transport is not configured yet.
    git -C "$TARGET" fetch --progress "$REPO_URL" main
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
    [[ ! -e "$TARGET" && ! -L "$TARGET" ]] || fail "$TARGET exists but is not a checkout."
    mkdir -p "$(dirname "$TARGET")"
    # A clone cut off by a power loss must not become the checkout.
    partial=$TARGET.partial
    rm -rf "$partial"
    git clone --progress "$REPO_URL" "$partial"
    mv "$partial" "$TARGET"
  fi
}

daemon_answers() { nix --extra-experimental-features nix-command store info --store daemon; }

install_nix() {
  step "Nix (official multi-user installer)"
  daemon_plist=/Library/LaunchDaemons/org.nixos.nix-daemon.plist
  if nix_unfinished ""; then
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
}

case "${1:-}" in
  --prepare)
    mark tools
    install_tools
    accept_xcode
    mark clone
    update_clone
    # Everything from here on runs from the checkout, so a fix to it reaches
    # the Mac with the next attempt instead of needing a new signed package.
    # Released packages pass these arguments, and start main's copy with
    # --unattended and SETUP_STARTED: keep all of them working on main. Without
    # that variable run_main_copy would restart forever.
    exec /bin/bash "$TARGET/scripts/bootstrap.sh" --repository "$REPO_URL" --install-nix
    ;;
  --install-nix)
    mark nix
    install_nix
    exit 0
    ;;
esac
install_tools
update_clone
install_nix
step "Setup wizard"
# stdin is this piped script; the wizard needs the terminal for its prompts.
exec "$TARGET/scripts/setup-mac.sh" "$@" </dev/tty
