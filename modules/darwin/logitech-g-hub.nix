{
  lib,
  local,
  pkgs,
  ...
}:
let
  # G HUB is installed (./homebrew.nix) only to update the G502 X LIGHTSPEED
  # mouse and receiver firmware and to edit its onboard profiles; the mouse
  # runs from onboard memory (docs/research/2026-12-01-g502-lightspeed-receiver-empty-reports.md).
  #
  # Its cask installs /Library/LaunchAgents/com.logi.ghub.plist, which runs
  # `lghub_system_tray --background` at every login (RunAtLoad, Aqua). That
  # starts the resident lghub_agent (about 100 MB, measured 2026-12-01), which
  # talks to the mouse over HID++ and, while G HUB's Onboard Memory Mode was
  # off, had switched the G502 X into host mode. Opening G HUB still works; it
  # just no longer starts at login.
  #
  # The cask also installs /Library/LaunchDaemons/com.logi.ghub.updater.plist:
  # a root daemon with RunAtLoad and KeepAlive (about 23 MB, always running)
  # that only updates the G HUB app itself. Firmware is flashed by the agent G
  # HUB starts when opened. To get a newer G HUB before a firmware check,
  # reinstall the cask (`brew reinstall --cask logitech-g-hub`); its URL is
  # unversioned and always serves the current installer.
  label = "com.logi.ghub";
  updaterLabel = "com.logi.ghub.updater";

  disableAgent = pkgs.writeShellApplication {
    name = "disable-logitech-g-hub-agent";
    text = ''
      uid=$(/usr/bin/id -u -- ${lib.escapeShellArg local.user})
      # disable is the durable half: recorded by LABEL in launchd's disabled
      # database, so reinstalling or upgrading the cask does not clear it
      # (same reasoning as ./adobe-updates.nix). bootout stops the current
      # login's instance; it fails harmlessly when nothing is loaded.
      /bin/launchctl bootout "gui/$uid/${label}" 2>/dev/null || true
      /bin/launchctl disable "gui/$uid/${label}"
      /bin/launchctl bootout "system/${updaterLabel}" 2>/dev/null || true
      /bin/launchctl disable "system/${updaterLabel}"
    '';
  };
in
{
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    echo "keeping the Logitech G HUB agent off at login..."
    ${lib.getExe disableAgent}
  '';
}
