# Location Services and the automatic time zone, on without the setup screen.
# Apple's setup turns both off when it skips that screen, so this must run after
# it: docs/operations/mdm.md.
#
# Apple has no profile or command for either, so this writes the two values that
# the daemons themselves keep. Tried on macOS 27.0.1 (26A434, GitHub's xcode-27
# runner, 2026-12-23): CoreLocation then reports Location Services on, and
# CoreTime an automatic time zone. `com.apple.timezone.auto`, which older guides
# name, changes nothing there. Each app still asks before it reads the location.
{ host, lib, ... }:
lib.mkIf (host == "travel-mac") {
  system.activationScripts.postActivation.text = lib.mkAfter ''
    location=(/usr/bin/sudo -H -u _locationd /usr/bin/defaults -currentHost)
    if [[ $("''${location[@]}" read com.apple.locationd LocationServicesEnabled 2>/dev/null) != 1 ]]; then
      echo >&2 "turning on Location Services..."
      # Never stop a rebuild or a first setup for this.
      if "''${location[@]}" write com.apple.locationd LocationServicesEnabled -bool true; then
        # It reads the value when it starts, and launchd starts it again. The
        # user keeps this off the one inside each iOS Simulator.
        /usr/bin/killall -u _locationd locationd || true
      else
        echo >&2 "warning: turn on Location Services in System Settings > Privacy & Security"
      fi
    fi
    /usr/bin/sudo -H -u _timed /usr/bin/defaults write com.apple.timed TMAutomaticTimeZoneEnabled -bool true \
      || echo >&2 "warning: turn on the automatic time zone in System Settings > General > Date & Time"
  '';
}
