{ lib, local, ... }:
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
  # Each host opts in separately. Only pmset on the target Mac can tell
  # activation whether Always is available.
  startOnPowerConnect = local.power.startOnPowerConnect or false;
  wanted = if startOnPowerConnect then "1" else "0";
in
# Leave the MacBook's battery, idle sleep and wake policies to macOS.
lib.mkIf (!(local.laptop or false)) {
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
    # With the opt-in, activation chooses one setting at runtime. Always
    # covers power failures too (support.apple.com/125517). Where pmset
    # lacks Always, activation sets autorestart if pmset supports it.
    #
    # Setting autorestartatconnect 1 cleared autorestart on the Studio:
    # autorestart read 1 before an activation on 2026-12-12 that ran just
    # `systemsetup -setRestartPowerFailure on` followed by
    # `pmset -c autorestartatconnect 1`, and read 0 afterwards.
    # Whether turning autorestart on clears autorestartatconnect is untested.
    # Leave nix-darwin's systemsetup write disabled throughout the opt-in.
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

  # extraActivation runs before nix-darwin's power step. On opt-out, disable
  # Always where supported, then let nix-darwin set restartAfterPowerFailure.
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    /bin/bash ${./power.sh} ${wanted} /usr/bin/pmset
  '';
}
