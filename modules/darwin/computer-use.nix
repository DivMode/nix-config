# ChatGPT's "Locked use", on without a click. Without it ChatGPT cannot use apps while
# the Mac is locked, as one with nobody in front of it is
# (https://learn.chatgpt.com/docs/computer-use#locked-use).
#
# Its switch in ChatGPT runs the same installer of OpenAI's and shows what that says
# (ChatGPT 26.1218). The installer puts a plug-in into /Library/Security and its rule
# before the password in how macOS unlocks the screen. Root needs no dialog for that:
# ./authorization-rights.nix.
#
# Turned off in ChatGPT, it is on again after the next rebuild. The other thing that
# computer use needs, seeing the screen, only a person can allow: docs/operations/mdm.md.
#
# ChatGPT also asks before it first uses an app, except in a chat with full access,
# which is the default here (../../ai/codex). So that no chat waits for an answer, the
# apps in use here are on its "Always-allowed apps" list, by the owner's decision on
# 2026-12-28. One removed there comes back, at the next login at the latest.
{
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  lockedUse = shell.writeShellApplication {
    name = "chatgpt-locked-use";
    text = ''
      installer="/Applications/ChatGPT.app/Contents/Resources/cua_node/lib/node_modules/@oai/sky/Codex Computer Use.app/Contents/SharedSupport/Codex Computer Use Installer.app"
      resources="$installer/Contents/Resources"
      tool="$resources/CodexComputerUseAuthorizationPluginInstallerTool"
      # Root runs it, so it has to be OpenAI's: the team of ChatGPT in ./mdm/apps.nix.
      /usr/bin/codesign --verify --deep --strict=symlinks \
        --test-requirement='=anchor apple generic and certificate leaf[subject.OU] = "2DC432GLL2"' "$installer"
      # The tool also says "not-installed" when it cannot read this rule.
      /usr/bin/security authorizationdb read system.login.screensaver > /dev/null 2>&1
      if [[ $("$tool" status "$resources") == "OK: not-installed" ]]; then
        echo >&2 "turning on ChatGPT's Locked use..."
        "$tool" install "$resources" >&2
      fi
      [[ $("$tool" status "$resources") == "OK: installed" ]]
    '';
  };

  known = import ./mdm/apps.nix { inherit lib; };
  # OpenAI keeps computer use out of password managers, terminals and ChatGPT itself,
  # whatever its list says. Leaving them out keeps it so if that ever changes.
  declared = lib.filter (app: app != null) (
    lib.attrValues (
      removeAttrs (known.casks // known.others) [
        "1password"
        "chatgpt"
        "ghostty"
      ]
    )
  );
  allowed =
    map (app: (lib.head app.clients).Identifier) declared
    ++ [
      # Gmail, and its stand-in from before the sign-in (../home/chrome-app-icons.nix).
      "com.google.Chrome.app.fmgjjmmmlfnkbppncabfkddbjimcfncm"
      "com.google.Chrome.app.efjjplgobicebomhdkdkgaligdjaebdn"
    ]
    # Apple's.
    ++ map (name: "com.apple.${name}") [
      "ActivityMonitor"
      "AppStore"
      "finder"
      "Home"
      "iBooksX"
      "iCal"
      "mail"
      "MobileSMS"
      "Music"
      "Notes"
      "PhotoBooth"
      "Photos"
      "Preview"
      "printcenter"
      "shortcuts"
      "systempreferences"
      "TextEdit"
    ];

  container = "Library/Group Containers/2DC432GLL2.com.openai.sky.CUAService";

  # ChatGPT keeps what its owner allowed in the same file, so this only adds to it.
  # ChatGPT reads it again when it changes (26.1218: `approvedBundleIdentifiers` in
  # app.asar and `persistentApprovalsModificationDate` in SkyComputerUseClient).
  allowApps = shell.writeShellApplication {
    name = "chatgpt-allow-apps";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      # macOS guards the folder. Without Full Disk Access it would ask the owner about
      # this job. Opening the first file here tells, and never asks.
      if ! head -c 1 "/Library/Application Support/com.apple.TCC/TCC.db" > /dev/null 2>&1; then
        echo >&2 "No Full Disk Access, so ChatGPT's list of allowed apps stays as it is."
        exit
      fi
      # macOS makes this when ChatGPT first starts, and that starts this job again.
      support="$HOME/${container}/Library/Application Support"
      if [[ ! -d $support ]]; then exit; fi
      mkdir -p "$support/Software"
      list="$support/Software/ComputerUseAppApprovals.json"
      saved() { if [[ -e $list ]]; then cat "$list"; fi; }
      before=$(saved)
      jq --null-input --argjson saved "''${before:-null}" \
        --slurpfile allowed ${pkgs.writeText "chatgpt-allowed-apps.json" (builtins.toJSON allowed)} \
        '$saved // {} | .approvedBundleIdentifiers |= (. // [] | . + ($allowed[0] - .))' > "$list.new"
      # ChatGPT has no lock to take. If it wrote in between, its version stays.
      now=$(saved)
      if [[ $now == "$before" && $now != "$(cat "$list.new")" ]]; then
        mv "$list.new" "$list"
      else
        rm "$list.new"
      fi
    '';
  };
in
{
  # After Homebrew, which installs ChatGPT. This never stops or holds up a rebuild or a
  # first setup, and the list at the end of that one then asks for it.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    ${pkgs.coreutils}/bin/timeout --kill-after=10 120 ${lib.getExe lockedUse} \
      || echo >&2 "warning: turn on Locked use in ChatGPT under Settings > Computer Use"
  '';

  # At login, after a rebuild that changes the list, and when ChatGPT gets its folder on a
  # new Mac. ./agent-launcher.nix gives it Full Disk Access on an enrolled Mac.
  home-manager.users.${local.user}.launchd.agents.chatgpt-allow-apps = {
    enable = true;
    config = {
      ProgramArguments = [ (lib.getExe allowApps) ];
      RunAtLoad = true;
      # The first file in there, 1 ms before the rest, and unchanged since (2026-12-28).
      # Not a folder: launchd also reports what changes deep inside one, so on
      # 2026-12-28 this job started itself again every 12 seconds.
      WatchPaths = [
        "${local.homeDirectory}/${container}/.com.apple.containermanagerd.metadata.plist"
      ];
      ProcessType = "Background";
      StandardErrorPath = "${local.homeDirectory}/Library/Logs/chatgpt-allow-apps.log";
    };
  };
}
