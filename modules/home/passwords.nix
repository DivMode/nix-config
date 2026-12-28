# The two switches in System Settings > General > AutoFill & Passwords > AutoFill
# from: Apple's Passwords off, 1Password on. ../darwin/chrome-policy.nix turns off
# Chrome's own password manager. AutoFill needs the owner signed in to 1Password.
{ lib, ... }:
let
  extension = "com.1password.1password.autofill-extension";
in
{
  # "Passwords", Apple's own. Undocumented: turning it off by hand on macOS 27.3.1
  # (2026-12-28) added this boolean to Safari's preferences. Writing it with
  # `defaults` changed what Apple's SafariFoundation framework answers to
  # `shouldAutoFillPasswordsFromApplePasswords`, both ways. If a macOS update makes
  # the switch come back, read the domain again after turning it off by hand.
  #
  # Leave `AutoFillPasswords` alone, which is AutoFill as a whole, and the profile
  # key `allowPasswordAutoFill`: 1Password names it as one that can stop its own
  # AutoFill (support.1password.com/macos-autofill). Apple's published profile
  # keys (github.com/apple/device-management, same day) have none for this switch.
  targets.darwin.defaults."com.apple.Safari".AutoFillFromiCloudKeychain = false;

  # `defaults import` succeeds even when macOS refuses the write, as it does on a
  # Mac without the profile's SystemPolicyAppData (./shottr.nix), so read it back.
  #
  # macOS keeps the "1Password" switch with its app extensions, not in a
  # preference. `pluginkit` also succeeds for an extension it doesn't know, so
  # name the extension's place when it is missing, and check for its `+`.
  home.activation.checkAutoFillProviders = lib.hm.dag.entryAfter [ "setDarwinDefaults" ] ''
    if [[ "$(/usr/bin/defaults read com.apple.Safari AutoFillFromiCloudKeychain 2>/dev/null || true)" != 0 ]]; then
      echo "note: macOS keeps this rebuild out of Safari's settings; in System Settings > General > AutoFill & Passwords, turn Passwords off, once" >&2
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
