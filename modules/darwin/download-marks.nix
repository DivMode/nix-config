# macOS asks "… is an app downloaded from the Internet. Are you sure you want to
# open it?" before the first open of anything a browser, AirDrop or an unpacker
# marked as downloaded. No profile key turns that off, so this job removes the
# mark from the apps, disk images and installer packages the owner downloads.
# ./homebrew.nix does the same for the declared apps. LaunchServices'
# LSQuarantine switch is not used: it stopped working in Big Sur
# (macos-defaults.com), and it made no difference between checked and unchecked.
#
# It removes a mark only after `spctl`, macOS's own Gatekeeper check, accepts the
# item. Anything else keeps its mark, and macOS asks or refuses as usual. A
# program that swaps the item between the check and the removal gets a file
# without a mark, and nothing else: root runs only `find` and `xattr -d`.
{
  config,
  host,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (config.system.build.agentPrivacy) identifier;
  folders = [
    "/Applications"
    "${local.homeDirectory}/Applications"
    local.downloadsDirectory
    "${local.homeDirectory}/Desktop"
  ];

  # clear-download-marks PROFILE FOLDER...
  clearDownloadMarks = shell.writeShellApplication {
    name = "clear-download-marks";
    text = ''
      # Without the profile that grants the signed launcher these folders
      # (./mdm/privacy.nix), looking at them would make macOS ask.
      [ -e "$1" ] || exit 0
      shift
      # `find` would complain about a missing folder on every pass.
      folders=()
      for folder; do if [ -d "$folder" ]; then folders+=("$folder"); fi; done
      mark=com.apple.quarantine

      accepted() {
        case ''${1,,} in
          *.app) set -- --type execute "$1" ;;
          *.pkg) set -- --type install "$1" ;;
          *.dmg) set -- --type open --context context:primary-signature "$1" ;;
        esac
        /usr/sbin/spctl --assess "$@" 2>/dev/null
      }

      # The event says that a folder changed, not that the copy into it is
      # finished or that a new subfolder already holds its app. So look again
      # every second: for at least ten seconds, which is also how soon launchd
      # would start this job again, and until nothing that arrived in the last
      # hour was written to for five. An unfinished app is refused, because files
      # its signature lists are missing. Half an hour is the limit, whatever is
      # still being written.
      arrived=(-ctime -60m)
      wanted=(-xattrname "$mark" -o "''${arrived[@]}")
      while :; do
        busy=
        while IFS= read -r -d "" item; do
          if [ -n "$(/usr/bin/find "$item" -ctime -5s -print -quit)" ]; then busy=1; fi
          [ -n "$(/usr/bin/find "$item" ! -type l -xattrname "$mark" -print -quit)" ] || continue
          accepted "$item" || continue
          echo "$(/bin/date +%FT%T) removing the download mark from $item"
          # As root, because some apps contain files that even their owner can't
          # write, and those refuse the change ("Permission denied").
          /usr/bin/sudo -n /usr/bin/find "$item" ! -type l -xattrname "$mark" \
            -exec /usr/bin/xattr -d "$mark" {} + ||
            echo "warning: $item may still ask before it first opens"
        # Safari downloads into a folder named "….download", and the finished
        # file leaving it starts this job again.
        done < <(/usr/bin/find "''${folders[@]}" -maxdepth 3 \
          -type d -iname "*.download" -prune -o \
          \( -type d -iname "*.app" -prune -o -type f \( -iname "*.dmg" -o -iname "*.pkg" \) \) \
          \( "''${wanted[@]}" \) -print0)
        if [ -z "$busy" ] && [ "$SECONDS" -ge 10 ]; then break; fi
        if [ "$SECONDS" -ge 1800 ]; then break; fi
        wanted=("''${arrived[@]}")
        /bin/sleep 1
      done
    '';
  };
in
{
  # Only the travel Mac has the profile so far.
  home-manager.users.${local.user} = lib.mkIf (host == "travel-mac") (
    { config, ... }:
    let
      log = "${config.home.homeDirectory}/Library/Logs/clear-download-marks.log";
    in
    {
      launchd.agents.clear-download-marks = {
        enable = true;
        config = {
          ProgramArguments = [
            (lib.getExe clearDownloadMarks)
            "/Library/Managed Preferences/${identifier}.privacy.plist"
          ]
          ++ folders;
          # At login too, for what arrived while the job was not loaded.
          RunAtLoad = true;
          WatchPaths = folders;
          # The owner may be about to open the app.
          ProcessType = "Interactive";
          StandardOutPath = log;
          StandardErrorPath = log;
        };
      };
    }
  );
}
