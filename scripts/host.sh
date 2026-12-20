# shellcheck shell=bash

# A broken link or invalid file must never silently turn a travel Mac into a
# second runner host. Studio generations from before the host file existed
# have a nix-darwin system but no file, so they still mean the Studio. A Mac
# with no nix-darwin system yet is a new Mac, and the host must be named.
nix_config_host() {
  local host="${1:-}" file=/etc/nix-config/host
  if [[ -z "$host" ]]; then
    if [[ -e "$file" || -L "$file" ]]; then
      host=$(<"$file") || return 1
    elif [[ -e /run/current-system ]]; then
      host=example-mac
    else
      echo "error: this Mac has no nix-darwin host yet; pass --host example-mac or --host travel-mac" >&2
      return 2
    fi
  fi
  case "$host" in
    example-mac|travel-mac) printf '%s\n' "$host" ;;
    *) echo "error: expected example-mac or travel-mac as the nix-darwin host" >&2; return 2 ;;
  esac
}

# Existing Studio backups keep their original title.
nix_config_note_title() {
  case "$1" in
    example-mac) printf '%s\n' 'nix-config local.nix' ;;
    travel-mac) printf 'nix-config local.nix (%s)\n' "$1" ;;
    *) return 2 ;;
  esac
}
