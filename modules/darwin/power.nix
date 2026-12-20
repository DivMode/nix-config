{
  host,
  lib,
  local,
  ...
}:
let
  # "Start up when power is connected: Always" (System Settings → Energy).
  # Apple (support.apple.com/125517): on a Mac mini (2024 or later), Mac Studio
  # (2025 or later) or iMac (2024 or later) with macOS 26.5 or later, the Mac
  # "will now automatically turn on whenever you connect it to power", however
  # it was shut down. That is what brings a host back after a long outage that
  # outlasted a UPS and ended in a graceful shutdown, once the UPS output turns
  # off and comes back: restartAfterPowerFailure below only covers an
  # unexpected loss. It acts only on a real AC edge; while a UPS keeps its
  # output up, nothing happens. Apple also asks for about 30 seconds without
  # power before reconnecting.
  #
  # pmset's key is `autorestartatconnect` (man pmset: "automatic restart on
  # power connect"), stored as "Automatic Restart On Power Connect" under
  # "AC Power" in /Library/Preferences/com.apple.PowerManagement.plist (read
  # back with plutil on a Mac Studio, macOS 27.0.1, 2026-12-12).
  #
  # Per machine, from local.nix: a laptop or a travelling Mac that is unplugged
  # and plugged in all day must not boot every time it meets a charger. So it
  # is off unless local.nix sets `power.startOnPowerConnect = true`, and off is
  # enforced too, so a machine without the setting never keeps it by accident.
  # On a Mac whose pmset does not list the capability, an opt-in fails
  # activation; without one there is nothing to turn off.
  #
  # The travel Mac never takes it, whatever local.nix says: its local.nix
  # starts as the restored copy of the Studio's (docs/setup/new-mac.md).
  startOnPowerConnect = host == "example-mac" && ((local.power or { }).startOnPowerConnect or false);
  wanted = if startOnPowerConnect then "1" else "0";
in
{
  # This machine stays awake and comes back by itself. It hosts long-running
  # work and is administered remotely, so an unattended sleep is an outage.
  power = {
    sleep = {
      # "Prevent automatic sleeping when the display is off". The display may
      # sleep; the machine may not.
      computer = "never";

      # Turn the display off after 30 minutes idle. There is no screen saver
      # (modules/home/screensaver.nix); macOS asks for the password when the
      # display wakes, after its own lock delay (sysadminctl -screenLock).
      display = 30;

      # "Put hard disks to sleep when possible" — off. Spinning storage back up
      # stalls whatever is running.
      harddisk = "never";
    };

    # "Start up automatically after a power failure". Without this the machine
    # stays dark after an outage and has to be woken physically.
    #
    # Not declared where "Always" (startOnPowerConnect, above) is on. Energy's
    # "Start up when power is connected" is one choice, and Always already
    # covers a power failure (Apple: it turns on "when power is restored after
    # a power failure"). Setting autorestartatconnect 1 cleared autorestart:
    # autorestart read 1 before an activation on 2026-12-12 that ran just
    # `systemsetup -setRestartPowerFailure on` followed by
    # `pmset -c autorestartatconnect 1`, and read 0 afterwards.
    # nix-darwin runs systemsetup on every activation; whether turning
    # autorestart on also clears autorestartatconnect is untested, so the two
    # are never both declared.
    restartAfterPowerFailure = if startOnPowerConnect then null else true;

    # "Restart automatically if the computer freezes". A hung server that waits
    # for someone to hold the power button is the same outage as a dark one.
    restartAfterFreeze = true;
  };

  # "Wake for network access" (pmset womp). nix-darwin applies it with
  # `systemsetup -setWakeOnNetworkAccess`. It already read 1 on 2026-10-06;
  # declared so a new machine gets it too.
  networking.wakeOnLan.enable = true;

  # Low Power Mode (pmset lowpowermode 0) has no nix-darwin option; verify it
  # with `pmset -g custom`.

  # pmset has no nix-darwin option, so activation reconciles it. It writes
  # only when the value differs, and it never restarts anything. It runs in
  # extraActivation, before nix-darwin's power step, so on a Mac where it
  # turns Always off the declared restartAfterPowerFailure is written last.
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    if /usr/bin/pmset -g cap | /usr/bin/grep -qw autorestartatconnect; then
      current=$(/usr/bin/pmset -g custom | /usr/bin/awk '/^AC Power:/ { ac = 1; next } /^[^ ]/ { ac = 0 } ac && $1 == "autorestartatconnect" { print $2 }')
      if [ "$current" != ${wanted} ]; then
        echo "setting start up when power is connected to ${wanted}..."
        /usr/bin/pmset -c autorestartatconnect ${wanted}
        current=$(/usr/bin/pmset -g custom | /usr/bin/awk '/^AC Power:/ { ac = 1; next } /^[^ ]/ { ac = 0 } ac && $1 == "autorestartatconnect" { print $2 }')
        if [ "$current" != ${wanted} ]; then
          echo "pmset did not keep autorestartatconnect=${wanted} (reads '$current')" >&2
          exit 1
        fi
      fi
    ${lib.optionalString startOnPowerConnect ''
      else
        echo "local.nix asks to start up when power is connected, but this Mac's pmset has no autorestartatconnect" >&2
        exit 1
    ''}
    fi
  '';
}
