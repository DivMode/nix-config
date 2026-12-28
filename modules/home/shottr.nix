# Shottr: screenshot capture, annotation and OCR. The cask is declared in
# ../darwin/homebrew.nix, and ./login-apps.nix opens it. Shottr runs with its own
# defaults, except that telemetry is off and a capture is copied to the clipboard
# without opening anything. On the Studio these have to be set in Shottr itself, once
# (below). Its hotkeys stay its own; Command-Shift-2 is an area.
#
# Shottr shows each capture by default, and at the first one it asks "Show small
# Preview or open the Editor?". It keeps the answer in `areaCaptureMode`: "preview"
# was read back from 1.10.0 after the owner had answered (2026-12-28). It is declared
# too, so that Shottr doesn't ask if somebody turns the showing on again.
#
# Its welcome window cannot be turned off in the free version: 1.10.0's program
# reads `showIntro` ("Don't show splash") only after a check that a copy without a
# licence fails. ./login-apps.nix opens it hidden, and then the window stays away.
#
# Shottr is sandboxed, so its preferences live in
# ~/Library/Containers/cc.ffitch.shottr/Data/Library/Preferences. `defaults`
# reaches that file through cfprefsd by bundle id, which is what Home
# Manager's `defaults import` uses. `allowTelemetry` was read back from the
# domain as a boolean after Shottr 1.9.3 wrote it (2026-11-11); it is on by
# default, and Shottr queued launch events within a minute of first start.
# `afterGrabCopy` and `afterGrabShow` were read back from the same version (commit
# 16d693d) and are still settings in 1.10.0's program.
#
# macOS guards another app's container. A rebuild started from T3 Code on the
# unmanaged Studio can neither read nor write these values: cfprefsd logged
# "rejecting read" and "rejecting write" for this domain on 2026-12-22. There
# the owner sets them in Shottr's own settings window. A managed Mac's profile
# grants the access (../darwin/mdm/privacy.nix, SystemPolicyAppData).
{
  lib,
  pkgs,
  ...
}:
let
  domain = "cc.ffitch.shottr";
  settings = {
    allowTelemetry = false;
    afterGrabCopy = true;
    afterGrabShow = false;
    areaCaptureMode = "preview";
  };
in
{
  targets.darwin.defaults.${domain} = settings;

  # Shottr keeps its settings in memory, so a changed value needs a restart.
  # Ordered quit, write, relaunch so nothing the app saves on its way out can
  # land on top of the declared value, and only when the stored value
  # differs: a rebuild that changes nothing here leaves Shottr alone. Quit
  # with the standard quit Apple event, not a signal, and waited on through
  # LaunchServices; see restartLinearMouse in ./mouse.nix for why.
  #
  # Settings that cannot be read are not settings that changed. Without that
  # check, four rebuilds in a row (2026-12-21 23:50 to 2026-12-22 01:17) quit and
  # reopened Shottr, and macOS had rejected the last one's write.
  home.activation.quitShottrForSettings =
    lib.hm.dag.entryBetween [ "setDarwinDefaults" ] [ "writeBoundary" ]
      ''
        shottrSettingsChanged=
        shottrPreferences="$HOME/Library/Containers/${domain}/Data/Library/Preferences/${domain}.plist"
        if [[ -r $shottrPreferences ]]; then
          shottrSettingsChanged=$(${pkgs.python3}/bin/python3 -I ${./defaults-changed.py} ${domain} ${pkgs.writeText "shottr-settings.json" (builtins.toJSON settings)})
        elif [[ -e $shottrPreferences ]]; then
          echo "note: macOS keeps this rebuild out of Shottr's settings; in Shottr, turn copying after a capture on, showing it off and telemetry off, once" >&2
        fi
        shottrWasRunning=0
        if [[ $shottrSettingsChanged == changed && -n "$(/usr/bin/lsappinfo find bundleid=${domain})" ]]; then
          shottrWasRunning=1
          run /usr/bin/osascript -e 'tell application id "${domain}" to quit' || true
          for _ in {1..50}; do
            [[ -n "$(/usr/bin/lsappinfo find bundleid=${domain})" ]] || break
            /bin/sleep 0.2
          done
          if [[ -n "$(/usr/bin/lsappinfo find bundleid=${domain})" ]]; then
            echo "warning: Shottr did not quit; its new settings apply at its next start" >&2
            shottrWasRunning=0
          fi
        fi
      '';

  home.activation.relaunchShottr =
    lib.hm.dag.entryAfter [ "setDarwinDefaults" "quitShottrForSettings" ]
      ''
        if [[ $shottrWasRunning == 1 && -d /Applications/Shottr.app ]]; then
          run /usr/bin/open -gj /Applications/Shottr.app \
            || echo "warning: Shottr was quit to apply its settings but could not be relaunched" >&2
        fi
      '';

}
