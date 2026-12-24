# Keeps the Gmail app that Chrome creates where the Dock looks for it
# (../darwin/dock.nix), with its dark icon.
#
# Chrome owns that app (../darwin/chrome-policy.nix) and breaks it in three ways,
# all seen on 2026-12-23 with Chrome 159, the first on a test Mac:
#
# 1. Before the sign-in to Google the policy gives a stand-in, Gmail.app, without
#    an icon. When Chrome next starts after the sign-in, it adds the real app
#    while the stand-in still has that name, so the real one becomes
#    "Gmail 1.app". Then it deletes the stand-in, and the Dock's icon is dead.
# 2. The policy counts for every Chrome on this Mac, also for the ones that
#    agents start with a throwaway profile. Each of those adds a stand-in here:
#    100 of them on the Studio.
# 3. Chrome takes the icon from the site's manifest, and macOS 26+ draws Gmail's
#    bare "M" shrunk inside a grey tile. The policy's custom_icon does not stick.
#    A Finder custom icon does (Get Info → paste an image; the `Icon\r` file plus a
#    Finder flag on the bundle), until Chrome builds the app again.
#
# So this runs when something in that folder changes, and at login. It restarts the
# Dock only when the Dock's Gmail tile belongs to another app than the one there now
# (when Gmail.app first appears, and once after the sign-in), or when the image below
# is a new one.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  home = config.home.homeDirectory;
  appsDir = "${home}/Applications/Chrome Apps.localized";

  # A square PNG on Apple's app-icon grid; option 3 of the 2026-10-06 icon page.
  icon = ./chrome-app-icons/gmail.png;

  # NSWorkspace -setIcon:forFile:options: is the API behind Get Info's paste.
  setIcon = pkgs.writeText "set-icon.js" ''
    function run([image, app]) {
      ObjC.import("AppKit");
      const icon = $.NSImage.alloc.initWithContentsOfFile(image);
      if (icon.isNil()) { throw new Error("cannot read " + image); }
      if (!$.NSWorkspace.sharedWorkspace.setIconForFileOptions(icon, app, 0)) {
        throw new Error("macOS refused to set the icon on " + app);
      }
    }
  '';

  keepGmail = shell.writeShellScript "keep-gmail-app" ''
    set -euo pipefail
    shopt -s nullglob
    cd ${lib.escapeShellArg appsDir} 2>/dev/null || exit 0
    about() { /usr/bin/plutil -extract "$2" raw -o - "$1/Contents/Info.plist" 2>/dev/null || true; }
    state=${lib.escapeShellArg "${config.xdg.stateHome}/chrome-app-icons"}
    wanted=${builtins.hashFile "sha256" icon}

    tidy() {
      local app profile changed=() failed=0
      for app in *.app; do
        if [[ -z $(about "$app" CFBundleIdentifier) ]]; then
          failed=1 # Chrome is still writing it.
          continue
        fi
        profile=$(about "$app" CrAppModeUserDataDir)
        if [[ $(about "$app" CrAppModeShortcutName) != Gmail || -z $profile ]]; then
          continue
        elif [[ $profile != ${lib.escapeShellArg "${home}/Library/Application Support/Google/Chrome/"}* ]]; then
          /bin/rm -rf -- "$app" || failed=1
        elif [[ ! -e Gmail.app ]]; then
          # -T never moves it into a Gmail.app that appeared just now.
          ${pkgs.coreutils}/bin/mv -T -- "$app" Gmail.app || failed=1
        fi
      done
      if [[ ! -d Gmail.app ]]; then return "$failed"; fi

      if [[ $(/bin/cat "$state/Gmail" 2>/dev/null || true) != "$wanted" ]]; then
        changed=(--icon-changed)
      fi
      if [[ -n ''${changed[*]} || ! -e Gmail.app/Icon$'\r' ]]; then
        /usr/bin/osascript -l JavaScript ${setIcon} ${icon} "$PWD/Gmail.app" || return 1
      fi
      ${pkgs.python3}/bin/python3 -I ${../darwin/dock.py} --refresh-app "$PWD/Gmail.app" "''${changed[@]}" || return 1
      /bin/mkdir -p "$state" && echo "$wanted" > "$state/Gmail" || return 1
      return "$failed"
    }

    # Chrome changes things for a few seconds, also in the middle of a step here, and
    # launchd forgets a change that comes while this runs (seen on a test Mac, macOS
    # 27.3.1). So go on until the folder is quiet, and try a failed step a few times.
    seen=
    status=1
    tries=5
    while now=$(/usr/bin/stat -f %Fm .); do
      if [[ $now == "$seen" ]] && ((status == 0 || --tries == 0)); then break; fi
      seen=$now
      /bin/sleep 2
      status=0
      tidy || status=1
    done
    exit "$status"
  '';
in
{
  launchd.agents.keep-gmail-app = {
    enable = true;
    config = {
      ProgramArguments = [ "${keepGmail}" ];
      RunAtLoad = true;
      WatchPaths = [ appsDir ];
      ProcessType = "Background";
      StandardErrorPath = "${home}/Library/Logs/keep-gmail-app.log";
    };
  };
}
