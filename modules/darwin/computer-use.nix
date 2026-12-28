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
{ lib, pkgs, ... }:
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
in
{
  # After Homebrew, which installs ChatGPT. This never stops or holds up a rebuild or a
  # first setup, and the list at the end of that one then asks for it.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    ${pkgs.coreutils}/bin/timeout --kill-after=10 120 ${lib.getExe lockedUse} \
      || echo >&2 "warning: turn on Locked use in ChatGPT under Settings > Computer Use"
  '';
}
