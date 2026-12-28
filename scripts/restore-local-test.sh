#!/usr/bin/env bash
# Use the wizard's restore path with real Nix and a file-backed stand-in for Connect.
set -euo pipefail

REPO_ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$REPO_ROOT/scripts/host.sh"
. "$REPO_ROOT/scripts/restore-local.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
NIX_BIN=$(command -v nix)
MAC_USER=replace-me
MAC_HOME=/Users/replace-me
MAC_SYSTEM=aarch64-darwin
host=travel-mac
machine=$(nix_config_travel_machine "Mac mini")
[[ $machine == travel-mac ]]
if nix_config_travel_machine "" 2>/dev/null; then
  echo "selected a backup for unknown hardware" >&2
  exit 1
fi
LOCAL_FILE="$work_dir/local.nix"
studio_note='nix-config local.nix'
travel_note='nix-config local.nix (travel-mac)'
printf 'import %s/local.example.nix // { ciRunnerVms = {}; power.startOnPowerConnect = true; }\n' \
  "$REPO_ROOT" >"$work_dir/$studio_note"

connect_note() {
  case "$1" in
    list)
      if [[ -f "$work_dir/$2" ]]; then printf 'fixture\t%s\n' "$2"; fi ;;
    get)
      [[ "$2" == fixture ]] || return 1
      cp "$work_dir/$3" "$4" ;;
    save)
      [[ "$2" == fixture && "$3" == "$travel_note" && ! -e "$work_dir/$3" ]] || return 1
      [[ "$(/usr/bin/stat -f %Lp "$4")" == 600 ]] || return 1
      cp "$4" "$work_dir/$3" ;;
    *) return 1 ;;
  esac
}

export NIX_CONFIG_UNATTENDED=1
export SETUP_CONNECT_REFERENCE='op://aaaaaaaaaaaaaaaaaaaaaaaaaa/eeeeeeeeeeeeeeeeeeeeeeeeee/access-token'
for mode in 0 1; do
  if NIX_CONFIG_UNATTENDED=$mode restore_local 2>"$work_dir/error"; then
    echo "accepted a missing launcher identity (unattended=$mode)" >&2
    exit 1
  fi
  [[ ! -e "$work_dir/$travel_note" && ! -e "$LOCAL_FILE" ]]
done
echo "PASS: manual and unattended restore require the preissued launcher before the first switch"
printf 'let example = import %s/local.example.nix; in example // { ciRunnerVms = {}; power.startOnPowerConnect = true; onePassword = example.onePassword // { travelLauncherReference = "op://ExampleVault/Launcher"; }; }\n' \
  "$REPO_ROOT" > "$work_dir/$studio_note"
studio_reference=$("$NIX_BIN" eval --raw --file "$REPO_ROOT/local.example.nix" onePassword.connectReference)
for reference in "" "$studio_reference" "op://aaaaaaaaaaaaaaaaaaaaaaaaaa/${studio_reference#op://*/}"; do
  if NIX_CONFIG_UNATTENDED=0 SETUP_CONNECT_REFERENCE="$reference" restore_local 2>"$work_dir/error"; then
    echo "manual recovery inherited the Studio token reference" >&2
    exit 1
  fi
  [[ ! -e "$work_dir/$travel_note" && ! -e "$LOCAL_FILE" ]]
done
echo "PASS: manual recovery requires a distinct travel Mac token reference before creating a note"
restore_local
cmp "$LOCAL_FILE" "$work_dir/$travel_note"
NIX_CONFIG_LOCAL="$LOCAL_FILE" "$NIX_BIN" eval --impure --expr '
  let local = import (builtins.toPath (builtins.getEnv "NIX_CONFIG_LOCAL")); in
  assert local.host == "travel-mac";
  assert !(local ? githubRunners || local ? ciRunnerVms || local ? releaseSockets);
  assert local.power.startOnPowerConnect;
  assert local.onePassword.connectReference == builtins.getEnv "SETUP_CONNECT_REFERENCE";
  true
' >/dev/null
echo "PASS: missing travel note derives a private copy with the travel Mac identity and shared power settings"

if SETUP_CONNECT_REFERENCE='op://aaaaaaaaaaaaaaaaaaaaaaaaaa/cccccccccccccccccccccccccc/access-token' restore_local 2>"$work_dir/error"; then
  echo "accepted a token reference for a different Mac" >&2
  exit 1
fi
echo "PASS: incomplete or mismatched travel notes rejected before publication"

# A hand-edited travel note must survive byte for byte, even without a Studio note.
printf '# preserved edit\n' >>"$work_dir/$travel_note"
mv "$work_dir/$studio_note" "$work_dir/original"
restore_local
cmp "$LOCAL_FILE" "$work_dir/$travel_note"
echo "PASS: existing travel note restored unchanged"

# A MacBook on the same Blueprint must never restore or replace the mini's
# note, which can contain the address and key reference for its home tunnel.
(
  cd "$REPO_ROOT"
  mini_note=$travel_note
  machine=$(nix_config_travel_machine "MacBook Pro")
  travel_note='nix-config local.nix (travel-macbook)'
  cp "$work_dir/original" "$work_dir/$studio_note"
  cp "$work_dir/$mini_note" "$work_dir/before"
  restore_local
  cmp "$LOCAL_FILE" "$work_dir/$travel_note"
  cmp "$work_dir/before" "$work_dir/$mini_note"
  NIX_CONFIG_LOCAL="$LOCAL_FILE" "$NIX_BIN" eval --impure --expr '
    let
      local = import (builtins.toPath (builtins.getEnv "NIX_CONFIG_LOCAL"));
      config = (builtins.getFlake "git+file://${toString ./.}").darwinConfigurations.travel-mac.config;
    in
    assert local.host == "travel-mac" && local.laptop;
    assert !(config.launchd.daemons ? home-vpn);
    assert config.power.sleep.computer == null;
    true
  ' >/dev/null
  printf '# laptop edit\n' >>"$work_dir/$travel_note"
  restore_local
  cmp "$LOCAL_FILE" "$work_dir/$travel_note"
  cp "$work_dir/$mini_note" "$work_dir/$travel_note"
  if restore_local 2>"$work_dir/error"; then
    echo "accepted a mini backup as a laptop configuration" >&2
    exit 1
  fi
)
echo "PASS: a MacBook keeps its own settings and rejects the mini's backup"

mv "$work_dir/original" "$work_dir/$travel_note"
if restore_local 2>"$work_dir/error"; then
  echo "accepted a Studio identity under the travel title" >&2
  exit 1
fi
grep -q 'cannot validate local.nix for travel-mac' "$work_dir/error"
echo "PASS: wrong identity refused before installation"
