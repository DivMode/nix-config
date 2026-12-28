# 1Password is the only thing macOS offers for passwords and passkeys. These are
# the two switches in System Settings > General > AutoFill & Passwords > AutoFill
# from. Chrome's own password manager is off in ../darwin/chrome-policy.nix, and
# signing in to 1Password stays the owner's.
{ lib, ... }:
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

  # "1Password". macOS keeps this one with its app extensions, not in a
  # preference. An extension it doesn't know yet is no error, and the next
  # rebuild turns it on.
  home.activation.use1PasswordAutoFill = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    run /usr/bin/pluginkit -e use -i com.1password.1password.autofill-extension \
      || echo "warning: macOS did not turn on 1Password's AutoFill" >&2
  '';
}
