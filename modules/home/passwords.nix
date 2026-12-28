# All of System Settings > General > AutoFill & Passwords: AutoFill on, under
# "AutoFill from" Apple's Passwords off and 1Password on, "Delete After Use" on, and
# "Set Up Codes In" 1Password.
# ../darwin/chrome-policy.nix turns off Chrome's own password manager. AutoFill
# needs the owner signed in to 1Password. The checklist on a new Mac shows if each one
# took (../../bootstrap/progress/src/bin/setup-checklist/checks.rs).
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

  # "Set Up Codes In": the app that opens a link or QR code for verification codes.
  # That page's one LaunchServices entitlement is to change the handler of this
  # scheme (codesign, macOS 27.3.1). It stayed on Passwords while 1Password was on
  # as a provider, so that switch doesn't cover it.
  nixConfig.defaultURLHandlers.otpauth = "com.1password.1password";

  # "Delete After Use": Messages and Mail delete a code once AutoFill has used it.
  # Undocumented. With the switch on, both domains hold the key (macOS 27.3.1), and
  # which one macOS reads is not known.
  targets.darwin.defaults."com.apple.onetimepasscodes".DeleteVerificationCodes = true;
  targets.darwin.defaults."com.apple.MobileSMS".DeleteVerificationCodes = true;

  # `defaults import` succeeds even when macOS refuses the write, as it does on a
  # Mac without the profile's SystemPolicyAppData (./shottr.nix), so read it back.
  #
  # macOS keeps the "1Password" switch with its app extensions, not in a
  # preference. `pluginkit` also succeeds for an extension it doesn't know, so
  # name the extension's place when it is missing, and check for its `+`.
  home.activation.checkAutoFillProviders = lib.hm.dag.entryAfter [ "setDarwinDefaults" ] ''
    switches="$(
      /usr/bin/defaults read com.apple.Safari AutoFillPasswords 2>/dev/null || true
      /usr/bin/defaults read com.apple.Safari AutoFillFromiCloudKeychain 2>/dev/null || true
      /usr/bin/defaults read com.apple.onetimepasscodes DeleteVerificationCodes 2>/dev/null || true
      /usr/bin/defaults read com.apple.MobileSMS DeleteVerificationCodes 2>/dev/null || true
    )"
    if [[ $switches != $'1\n0\n1\n1' ]]; then
      echo "note: macOS keeps this rebuild out of the settings of Safari or Messages; in System Settings > General > AutoFill & Passwords, turn AutoFill on, Passwords off and Delete After Use on, once" >&2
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
