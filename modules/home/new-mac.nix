# What a new Mac takes over from the Studio, so that its owner sets nothing up
# again: Raycast's settings, and a link to the Studio's T3 server that needs no
# account. The Studio keeps both ready in 1Password, and the new Mac fetches them
# through Connect. ./login-apps.nix runs these scripts.
{
  config,
  lib,
  local,
  pkgs,
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };

  scripts = lib.fileset.toSource {
    root = ../../scripts;
    fileset = lib.fileset.unions [
      ../../scripts/onepassword-connect-note.py
      ../../scripts/onepassword_connect.py
    ];
  };

  # Private data: both notes and their copies here are only for this user.
  common = ''
    umask 077
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    vault=${lib.escapeShellArg (local.onePassword.vault or "")}
    note() {
      timeout 60 ${pkgs.python3}/bin/python3 -I ${scripts}/onepassword-connect-note.py \
        ${lib.escapeShellArg config.nixConfig.secrets.onePassword.connect.envPath} "$@"
    }
  '';
  raycastNote = "nix-config Raycast settings";
  t3Note = "nix-config T3 links";

  # Raycast's own weekly backups (its backend/index.mjs, 2.18.1), below the home
  # directory. Each one holds every setting, hotkey and extension. backup.key
  # opens them, so nobody types a password.
  backups = "Library/Application Support/.com.raycast.macos.backups/rayconfig";
in
{
  inherit backups;

  # On the Studio: save three fresh T3 links and the newest backup.
  share = shell.writeShellApplication {
    name = "share-with-new-macs";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.findutils
      pkgs.jq
    ];
    text = ''
      ${common}
      backups="$HOME/${backups}"
      status=0

      # Each link adds one Mac and then stops working. Unused ones expire. The
      # address is the public one of T3 Connect, so it works away from home too.
      host=$(jq -er .connectTunnel.hostname "$HOME/.t3/userdata/server-runtime.json") &&
        for _ in 1 2 3; do
          "$HOME/.local/bin/t3" auth pairing create --ttl 30d --label "New Mac" \
            --base-url "https://$host/" --json |
            jq -er '"t3code://pair?pairingUrl=" + (.pairUrl | @uri)'
        done > "$work/t3" && note save "$vault" "${t3Note}" "$work/t3" || status=1

      # After the links, because Raycast may still be writing when this starts.
      newest=$(find "$backups" -type f -name '*Z-????????.rayconfig' | sort | tail -n 1) &&
        [[ -s $backups/backup.key ]] && {
        basename "$newest" && echo "$(< "$backups/backup.key")" && base64 "$newest"
      } > "$work/raycast" && note save "$vault" "${raycastNote}" "$work/raycast" || status=1

      exit "$status"
    '';
  };

  # On a new Mac: put the backup where Raycast looks for it. Raycast then opens its
  # own restore page at its next start, and one press of Import finishes it.
  # A Mac that has backups of its own is not new, and nothing here touches it.
  restoreRaycast = shell.writeShellApplication {
    name = "restore-raycast";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      ${common}
      backups="$HOME/${backups}"
      if [[ -e $backups/backup.key ]]; then exit 0; fi
      note get "$vault" "${raycastNote}" "$work/raycast"
      name=$(sed -n 1p "$work/raycast")
      if [[ ! $name =~ ^[0-9]{8}T[0-9]{6}Z-[0-9a-f]{8}[.]rayconfig$ ]]; then
        echo "Unexpected Raycast backup in 1Password." >&2
        exit 1
      fi
      tail -n +3 "$work/raycast" | base64 -d > "$work/$name"
      sed -n 2p "$work/raycast" > "$work/backup.key"
      printf %s "$backups/$name" > "$work/pending-restore"
      mkdir -p "$backups"
      # Raycast acts on pending-restore, so that one comes last.
      mv "$work/$name" "$work/backup.key" "$backups/"
      mv "$work/pending-restore" "$backups/"
    '';
  };

  # On a new Mac: open one link. T3 asks "Add the backend at …?" and keeps the
  # connection after one yes. It writes connection-catalog.json only when it
  # saves a connection, so until then the next login asks again.
  linkT3 = shell.writeShellApplication {
    name = "link-t3";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      ${common}
      app="/Applications/T3 Code (Beta).app"
      if [[ ! -d $app || -e $HOME/.t3/userdata/connection-catalog.json ]]; then exit 0; fi
      note get "$vault" "${t3Note}" "$work/t3"
      link=$(sed -n 1p "$work/t3")
      if [[ $link != "t3code://pair?"* ]]; then
        echo "No T3 link is left in 1Password." >&2
        exit 1
      fi
      # Take it off the list first: a link works once.
      { sed 1d "$work/t3"; echo "Used up."; } > "$work/rest"
      note save "$vault" "${t3Note}" "$work/rest" > /dev/null || true
      /usr/bin/open -a "$app" "$link"
    '';
  };
}
