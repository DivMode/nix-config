{ lib, pkgs, ... }:
let
  # Apple exposes no typed nix-darwin option for individual symbolic hotkeys,
  # and nix-darwin#518 (the request for exactly this) is still unresolved.
  #
  # `system.defaults.CustomUserPreferences` is the idiomatic escape hatch, but
  # it must NOT be used for this key. It emits
  #   defaults write <domain> <key> '<plist of everything you declared>'
  # which REPLACES the whole `AppleSymbolicHotKeys` dictionary, silently
  # deleting every shortcut not re-enumerated in Nix — Mission Control and the
  # Spaces-switching bindings (79, 80, 81, 82, 164) among them. `-dict-add`
  # merges a single entry instead, so only the IDs declared here are touched.
  #
  # The payload is generated with `lib.generators.toPlist`, the same generator
  # CustomUserPreferences uses, rather than hand-written XML. That is what makes
  # the value types correct by construction. It matters: old-style ASCII plist
  # syntax has no scalar number type, so `-dict-add 64 '{ enabled = 0; }'`
  # stores the *string* "0", macOS ignores it, and the shortcut stays live. That
  # exact bug shipped on 2026-08-13 and looked like a total no-op.
  #
  # Each entry is written whole, including `value`: `-dict-add` replaces the
  # value stored under a shortcut ID rather than merging into it, so an entry
  # written without `parameters` loses its key binding and the Keyboard settings
  # pane can repopulate and re-enable it.
  #
  # parameters = [ ASCII character; virtual key code; modifier mask ]
  #   32, 49  = Space
  #   50, 19  = 2
  #   1048576 = Command
  #   1179648 = Command+Shift
  #   1572864 = Command+Option
  symbolicHotkeys = {
    # Copy the selected area of the screen to the clipboard, moved here from
    # macOS's Control-Command-Shift-4. The owner takes screenshots with
    # Command-Shift-2, which was Shottr's area key until 2026-12-22. Shottr
    # keeps asking an unlicensed user to buy it (shottr.cc/purchase.html), and
    # macOS's own capture also needs no Screen Recording approval.
    "31" = hotkeyEntry 1 [
      50
      19
      1179648
    ];
    # Show Spotlight search — freed for Raycast, which binds Command-Space.
    "64" = hotkeyEntry 0 [
      32
      49
      1048576
    ];
    # Show Finder search window. Spotlight's other shortcut; disabled because
    # Spotlight is unused. This is not Finder's own Command-F search, and
    # Spotlight indexing stays enabled so Raycast file search keeps working.
    "65" = hotkeyEntry 0 [
      32
      49
      1572864
    ];
  };

  # `enabled` is an integer rather than a boolean to match the representation
  # macOS itself writes for the neighbouring shortcut entries.
  hotkeyEntry = enabled: parameters: {
    inherit enabled;
    value = {
      inherit parameters;
      type = "standard";
    };
  };

  writeHotkey = id: entry: ''
    run /usr/bin/defaults write com.apple.symbolichotkeys AppleSymbolicHotKeys \
      -dict-add ${lib.escapeShellArg id} ${
        lib.escapeShellArg (lib.generators.toPlist { escape = true; } entry)
      }
  '';
in
{
  # Only the declared shortcut IDs are touched, so input-source shortcuts,
  # Mission Control, and every unrelated symbolic hotkey survive untouched.
  #
  # Written, and `activateSettings -u` run, only when the stored entries differ
  # from these: the owner's rule (2026-10-06) is that a rebuild refreshes
  # nothing whose settings did not change. ./defaults-changed.py compares just
  # the declared IDs inside the shared AppleSymbolicHotKeys dictionary.
  home.activation.symbolicHotkeys = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    symbolicHotkeysChanged=$(${pkgs.python3}/bin/python3 -I ${./defaults-changed.py} \
      com.apple.symbolichotkeys ${
        pkgs.writeText "symbolic-hotkeys.json" (
          builtins.toJSON {
            AppleSymbolicHotKeys = symbolicHotkeys;
          }
        )
      })
    if [[ $symbolicHotkeysChanged == changed ]]; then
      ${lib.concatStrings (lib.mapAttrsToList writeHotkey symbolicHotkeys)}
      run /System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings -u
    fi
  '';

  # The Spotlight menu-bar icon is NOT handled here. An earlier entry in this
  # file tried to remove it by disabling the com.apple.Spotlight LaunchAgent;
  # that mechanism was a verified no-op and was removed on 2026-09-01. The
  # disable flag persisted exactly as designed — `launchctl print-disabled`
  # listed the agent as disabled — while the agent showed `state = running`
  # with a live pid after multiple reboots: macOS records but does not honour
  # the gui-domain disable for this SIP-protected system agent, so the icon
  # returned at every login while the activation message promised otherwise.
  # The icon is owned by modules/home/menu-bar.nix now, via the ByHost
  # MenuItemHidden preference that Spotlight itself honours. Full evidence:
  # docs/research/2026-09-01-menu-bar-status-items-sequoia.md.
}
