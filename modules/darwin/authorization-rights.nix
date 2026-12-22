{ lib, pkgs, ... }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };

  # An app that installs its own root helper with SMJobBless asks macOS for this
  # right. Apple's rule wants an administrator's password, so OrbStack Helper
  # stopped the travel Mac's unattended setup in December 2026 with a password
  # box (authd, 06:40:50 UTC, right after ../home/orbstack.nix ran
  # `orb config`). UniFi Endpoint and Adobe Acrobat name the same right in their
  # programs. `is-admin` is Apple's own rule for "the asking user is an
  # administrator", without the password.
  #
  # This gives an administrator's programs nothing new: ./sudo.nix already lets
  # them become root without a password. SMJobBless still installs only a helper
  # whose signature the app names. Leave other rights alone until a declared app
  # is seen asking for one.
  #
  # No profile can set a right: apple/device-management release 27.3 has no
  # payload for it. An OS update may restore Apple's rules
  # (https://developer.apple.com/forums/thread/780188), so every activation
  # checks. On macOS 27.0.1 authd refuses to change only
  # com.apple.trust-settings.admin (the one name in its built-in list).
  allowHelpers = shell.writeShellApplication {
    name = "allow-privileged-helpers";
    text = ''
      right=com.apple.ServiceManagement.blesshelper
      # Apple's own rule for this right has no "rule" key to extract.
      rule=$(/usr/bin/security authorizationdb read "$right" 2>/dev/null \
        | /usr/bin/plutil -extract rule json -o - - 2>/dev/null) || rule=""
      if [ "$rule" != '["is-admin"]' ]; then
        echo >&2 "letting administrators' apps install their helpers without a password..."
        # A refusal brings the password box back. It must not stop a setup.
        /usr/bin/security authorizationdb write "$right" is-admin \
          || echo >&2 "warning: macOS refused the change to $right; apps that install a helper will ask for a password"
      fi
    '';
  };
in
{
  # Before Home Manager's fragment, whose OrbStack step makes the request.
  system.activationScripts.postActivation.text = lib.mkBefore ''
    ${lib.getExe allowHelpers}
  '';
}
