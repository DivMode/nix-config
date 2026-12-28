# The switches in System Settings > General > AutoFill & Passwords: AutoFill on,
# and under "AutoFill from" Apple's Passwords off and 1Password on.
# ../darwin/chrome-policy.nix turns off Chrome's own password manager. AutoFill
# needs the owner signed in to 1Password.
{ lib, ... }:
let
  extension = "com.1password.1password.autofill-extension";
in
{
  # Both undocumented, and found by turning them off by hand on macOS 27.3.1
  # (2026-12-28), which changed these booleans in Safari's preferences. Apple's
  # SafariFoundation framework answers `shouldAutoFillPasswords` and
  # `shouldAutoFillPasswordsFromApplePasswords` from them. If a macOS update makes a
  # switch come back, read the domain again after turning it off by hand.
  #
  # Not a profile's job: `allowPasswordAutoFill` can only forbid AutoFill, also
  # 1Password's (support.1password.com/macos-autofill), and none of Apple's published
  # keys (github.com/apple/device-management, same day) names one provider.
  targets.darwin.defaults."com.apple.Safari" = {
    # AutoFill as a whole. While it is off, no provider can fill through macOS
    # AutoFill. 1Password's Chrome extension and Universal Autofill don't need it.
    AutoFillPasswords = true;
    # "Passwords", Apple's own.
    AutoFillFromiCloudKeychain = false;
  };

  # `defaults import` succeeds even when macOS refuses the write, as it does on a
  # Mac without the profile's SystemPolicyAppData (./shottr.nix), so read it back.
  #
  # macOS keeps the "1Password" switch with its app extensions, not in a
  # preference. `pluginkit` also succeeds for an extension it doesn't know, so
  # name the extension's place when it is missing, and check for its `+`.
  home.activation.checkAutoFillProviders = lib.hm.dag.entryAfter [ "setDarwinDefaults" ] ''
    autoFill="$(/usr/bin/defaults read com.apple.Safari AutoFillPasswords 2>/dev/null || true)"
    autoFillFromApple="$(/usr/bin/defaults read com.apple.Safari AutoFillFromiCloudKeychain 2>/dev/null || true)"
    if [[ $autoFill != 1 || $autoFillFromApple != 0 ]]; then
      echo "note: macOS keeps this rebuild out of Safari's settings; in System Settings > General > AutoFill & Passwords, turn AutoFill on and Passwords off, once" >&2
    fi

    onePasswordAutoFill="/Applications/1Password.app/Contents/PlugIns/1Password Autofill Extension.appex"
    if [[ -z "$(/usr/bin/pluginkit -mA -i ${extension} || true)" && -d $onePasswordAutoFill ]]; then
      run /usr/bin/pluginkit -a "$onePasswordAutoFill" || true
    fi
    run /usr/bin/pluginkit -e use -i ${extension} || true
    if [[ "$(/usr/bin/pluginkit -mA -i ${extension} || true)" != +* ]]; then
      echo "warning: 1Password's AutoFill is not on; open 1Password, then rebuild" >&2
    fi
  '';
}
