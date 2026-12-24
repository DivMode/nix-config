# Universal Control: one keyboard and mouse for the Studio and the mini when they
# stand side by side. What stays manual is in docs/operations/t3-host.md.
#
# Apple requires Wi-Fi, Bluetooth and Handoff to be on, on both Macs
# (support.apple.com/102459). Bluetooth already is, and macOS has no command for it.
{ lib, local, ... }:
{
  # Per-host preferences, which nix-darwin has no option for. The keys are the ones
  # in the Displays and AirDrop & Handoff panes of macOS 27.0.1 (DisplaysExt and
  # AirDropHandoffExtension).
  home-manager.users.${local.user}.targets.darwin.currentHostDefaults = {
    "com.apple.universalcontrol" = {
      Disable = false;
      # "Push through the edge of a display to connect a nearby Mac or iPad"
      DisableMagicEdges = false;
      AutomaticallyReconnect = true;
    };
    "com.apple.coreservices.useractivityd" = {
      ActivityAdvertisingAllowed = true;
      ActivityReceivingAllowed = true;
    };
  };

  # The Studio is on Ethernet and had Wi-Fi off. Universal Control found the owner's
  # other device there, but every connection to it ended in RPErrorDomain -6722
  # (2026-12-24). It still sends over the cable, which comes first in its service
  # order, but its .local name now has a Wi-Fi address too.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    # Never stop a rebuild or a first setup for this.
    wifi=$(/usr/sbin/networksetup -listallhardwareports |
      /usr/bin/awk '/^Hardware Port: Wi-Fi$/ { getline; print $2; exit }') || true
    if [[ -n $wifi && $(/usr/sbin/networksetup -getairportpower "$wifi") == *": Off" ]]; then
      echo >&2 "turning on Wi-Fi..."
      /usr/sbin/networksetup -setairportpower "$wifi" on \
        || echo >&2 "warning: turn on Wi-Fi in System Settings > Wi-Fi"
    fi
  '';
}
