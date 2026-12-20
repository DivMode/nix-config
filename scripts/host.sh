# shellcheck shell=bash

# Older Studio generations predate the host file. A broken link or invalid
# file must never silently turn a travel Mac into a second runner host.
nix_config_host() {
  local host="${1:-}" file=/etc/nix-config/host
  if [[ -z "$host" ]]; then
    if [[ -e "$file" || -L "$file" ]]; then
      host=$(<"$file") || return 1
    else
      host=example-mac
    fi
  fi
  case "$host" in
    example-mac|travel-mac) printf '%s\n' "$host" ;;
    *) echo "error: expected example-mac or travel-mac as the nix-darwin host" >&2; return 2 ;;
  esac
}
