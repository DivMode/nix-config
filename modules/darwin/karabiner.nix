# Karabiner-Elements opens its settings window by itself while it thinks its
# setup is incomplete, and never closes it, so it stayed in the Dock of a freshly
# set up Mac (travel Mac, 2026-12-22). Two of the reasons in its source (17.0.0,
# ConsoleUserServer/settings_window_guidance_manager.hpp) are below; that Mac's
# log was not read, so the actual one is not known. The settings themselves
# are in ../home/karabiner.nix.
{
  config,
  lib,
  local,
  unattended,
  ...
}:
let
  home = config.home-manager.users.${local.user};
  directory = "${home.home.homeDirectory}/.config/karabiner";
  log = "${home.xdg.dataHome}/karabiner/log/console_user_server.log";
  asUser = ''launchctl asuser "$(id -u -- ${lib.escapeShellArg local.user})" sudo --user=${lib.escapeShellArg local.user} --'';
in
{
  # One reason is a missing keyboard type, which is in our settings. Home Manager
  # writes those only after Homebrew has installed and started Karabiner, so on a
  # new Mac put them there first.
  system.activationScripts.preActivation.text = lib.mkAfter ''
    if [ ! -e /Applications/Karabiner-Elements.app ] && [ ! -e ${lib.escapeShellArg directory} ] \
      && [ ! -L ${lib.escapeShellArg directory} ]; then
      ${asUser} /bin/mkdir -p ${lib.escapeShellArg directory}
      ${asUser} /usr/bin/install -m 0644 ${home.nixConfig.karabiner.configuration} ${lib.escapeShellArg "${directory}/karabiner.json"}
    fi
  '';

  # Another is a keyboard driver that needs more than three seconds to start. This
  # closes the window whatever the reason was, but only during first setup, and
  # only once Karabiner logs that nothing is missing.
  system.activationScripts.postActivation.text = lib.mkIf unattended (
    lib.mkAfter ''
      if /usr/bin/awk '
        /\[console_user_server\] version / { setup = "none"; alert = "none" }
        /settings_window_guidance_setup changed: / { setup = $NF }
        /settings_window_guidance_alert changed: / { alert = $NF }
        END { exit !(setup == "none" && alert == "none") }
      ' ${lib.escapeShellArg log} 2>/dev/null; then
        /usr/bin/killall Karabiner-Elements 2>/dev/null || true
      fi
    ''
  );
}
