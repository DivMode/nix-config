# ChatGPT's "Locked use", on without a click. Without it ChatGPT cannot use apps while
# the Mac is locked, as one with nobody in front of it is
# (https://learn.chatgpt.com/docs/computer-use#locked-use).
#
# Its switch in ChatGPT runs the same installer of OpenAI's and shows what that says
# (ChatGPT 26.1218). The installer puts a plug-in into /Library/Security and its rule
# before the password in how macOS unlocks the screen. The password still works. Root
# needs no dialog for that: ./authorization-rights.nix.
#
# Turned off in ChatGPT, it is on again after the next rebuild. The other thing that
# computer use needs, seeing the screen, only a person can allow: docs/operations/mdm.md.
{ lib, pkgs, ... }:
let
  chatgpt = (import ./mdm/apps.nix { inherit lib; }).casks.chatgpt;
  requirement = (lib.head chatgpt.clients).CodeRequirement;
  installer = "${chatgpt.path}/Contents/Resources/cua_node/lib/node_modules/@oai/sky/Codex Computer Use.app/Contents/SharedSupport/Codex Computer Use Installer.app/Contents/Resources";
in
{
  # After Homebrew, which installs ChatGPT.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    if [[ $(/usr/bin/security authorizationdb read system.login.screensaver 2>/dev/null) != *com.openai.sky.CUAService.AuthorizationPlugin.remote* ]]; then
      echo >&2 "turning on ChatGPT's Locked use..."
      installer=${lib.escapeShellArg installer}
      # Never stop a rebuild or a first setup for this. The list at its end asks for it then.
      if ! /usr/bin/codesign --verify --deep --strict=symlinks ${lib.escapeShellArg "--test-requirement==${requirement}"} ${lib.escapeShellArg chatgpt.path} \
        || ! ${pkgs.coreutils}/bin/timeout 120 "$installer/CodexComputerUseAuthorizationPluginInstallerTool" install "$installer" >&2; then
        echo >&2 "warning: turn on Locked use in ChatGPT under Settings > Computer Use"
      fi
    fi
  '';
}
