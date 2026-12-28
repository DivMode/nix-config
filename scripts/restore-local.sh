# shellcheck shell=bash
# Sourced by setup-mac.sh. The wizard supplies the detected Mac and connect_note.

# Check the selected flake host before installing a file or saving a new note.
# Nix diagnostics can include lines from the private file. So show only what it
# downloads and which files it reads, and only where setup-mac.sh asks for it:
# on a new Mac this is minutes of downloads that looked like a setup that hangs.
adopt_local() (
  cd "$REPO_ROOT"
  if [[ -n ${before_login:-} ]]; then mark build; fi
  echo "Checking your whole list with your private details"
  export MAC_USER MAC_SYSTEM MAC_HOME
  NIX_CONFIG_LOCAL="$1" SETUP_HOST="$host" SETUP_MACHINE="$machine" STUDIO_LOCAL="${2:-}" \
    NIX_CONFIG="extra-experimental-features = nix-command flakes" \
    "$NIX_BIN" eval ${nix_steps[@]+"${nix_steps[@]}"} --impure --expr '
      let
        local = import (builtins.toPath (builtins.getEnv "NIX_CONFIG_LOCAL"));
        studio = builtins.getEnv "STUDIO_LOCAL";
        laptop = builtins.getEnv "SETUP_MACHINE" == "travel-macbook";
        reference = builtins.getEnv "SETUP_CONNECT_REFERENCE";
        unattended = builtins.getEnv "NIX_CONFIG_UNATTENDED" == "1";
        flake = builtins.getFlake "git+file://${toString ./.}";
      in
      assert local.user == builtins.getEnv "MAC_USER";
      assert local.system == builtins.getEnv "MAC_SYSTEM";
      assert local.homeDirectory == builtins.getEnv "MAC_HOME";
      assert (local.laptop or false) == laptop;
      assert studio == "" || local == (import ./lib/host-identity.nix).forTravelSetup (import (builtins.toPath studio)) reference laptop;
      assert !unattended || (
        builtins.match "op://[a-z0-9]{26}/[a-z0-9]{26}/access-token" reference != null &&
        local.onePassword.connectReference == reference &&
        local.onePassword.vault != "" && local.git.signingKeyReference != ""
      );
      builtins.seq flake.darwinConfigurations.${builtins.getEnv "SETUP_HOST"}.system.drvPath true
    ' 2>&1 >/dev/null | /usr/bin/sed -lnE \
      -e "s|^@nix .*\"msg\":\"evaluating file '(/nix/store/[^/]*/)?([^']*)'.*|Reading \2|p" \
      -e '/^@nix \{"action":"(start|stop|result)"/p' >&2 || {
      echo "error: cannot validate local.nix for $host. Check downloads, host, laptop setting, account, home, architecture, Connect token reference, launcher and identity." >&2
      exit 1
    }
)

restore_local() (
  cd "$REPO_ROOT"
  umask 077
  restore_dir=$(mktemp -d "$REPO_ROOT/.local.nix.restore.XXXXXX")
  trap 'rm -rf "$restore_dir"' EXIT
  restored="$restore_dir/local.nix"
  title=$(nix_config_note_title "$machine") || exit 1
  source_title=$title
  notes=$(connect_note list "$title") || exit 1
  # Only a successful, empty lookup can trigger first-time derivation.
  if [[ -z "$notes" && "$host" == travel-mac ]]; then
    if [[ -z ${SETUP_CONNECT_REFERENCE:-} ]]; then
      echo "error: creating a travel note requires SETUP_CONNECT_REFERENCE for the travel Mac's own Connect token item." >&2
      exit 1
    fi
    source_title=$(nix_config_note_title example-mac)
    notes=$(connect_note list "$source_title") || exit 1
  fi
  if [[ -z "$notes" || "$notes" == *$'\n'* ]]; then
    echo "error: expected exactly one '$source_title' Secure Note visible to Connect." >&2
    exit 1
  fi
  vault=${notes%%$'\t'*}
  if [[ "$source_title" == "$title" ]]; then
    connect_note get "$vault" "$title" "$restored" || exit 1
    adopt_local "$restored" || exit 1
  else
    studio="$restore_dir/studio.nix"
    connect_note get "$vault" "$source_title" "$studio" || exit 1
    NIX_CONFIG_LOCAL="$studio" SETUP_MACHINE="$machine" NIX_CONFIG="extra-experimental-features = nix-command flakes" \
      "$NIX_BIN" eval --impure --raw --expr '
        let
          inherit ((builtins.getFlake "git+file://${toString ./.}").inputs.nixpkgs) lib;
          studio = import (builtins.toPath (builtins.getEnv "NIX_CONFIG_LOCAL"));
          travel = (import ./lib/host-identity.nix).forTravelSetup studio (builtins.getEnv "SETUP_CONNECT_REFERENCE")
            (builtins.getEnv "SETUP_MACHINE" == "travel-macbook");
        in lib.generators.toPretty {} travel + "\n"
      ' >"$restored" 2>/dev/null || {
        echo "error: could not derive travel-mac local.nix. Use op://<VaultID>/<ItemID>/access-token for a different item from the Studio's." >&2
        exit 1
      }
    adopt_local "$restored" "$studio" || exit 1
    connect_note save "$vault" "$title" "$restored" >/dev/null || exit 1
  fi
  mv "$restored" "$LOCAL_FILE"
)
