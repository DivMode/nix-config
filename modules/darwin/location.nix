# Location Services and the automatic time zone, on without the setup screen.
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
      "''${location[@]}" write com.apple.locationd LocationServicesEnabled -bool true
      # It reads the value when it starts, and launchd starts it again.
      /usr/bin/killall locationd || true
    fi
    /usr/bin/sudo -H -u _timed /usr/bin/defaults write com.apple.timed TMAutomaticTimeZoneEnabled -bool true
  '';
}
