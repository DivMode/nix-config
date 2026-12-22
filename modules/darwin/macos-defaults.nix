{
  host,
  lib,
  local,
  unattended,
  ...
}:
let
  travel = host == "travel-mac";
  firstSetup = travel && unattended;
in
{
  system.defaults = {
    NSGlobalDomain = {
      AppleInterfaceStyle = lib.mkIf travel "Dark";
      AppleInterfaceStyleSwitchesAutomatically = lib.mkIf travel false;
      ApplePressAndHoldEnabled = false;
      InitialKeyRepeat = 15;
      KeyRepeat = 2;
      NSNavPanelExpandedStateForSaveMode = true;
      NSNavPanelExpandedStateForSaveMode2 = true;
      "com.apple.swipescrolldirection" = true;
    };

    finder = {
      AppleShowAllExtensions = true;
      FXDefaultSearchScope = "SCcf";
      FXPreferredViewStyle = "clmv";
      NewWindowTarget = "Home";
      ShowPathbar = true;
      ShowStatusBar = true;
      _FXEnableColumnAutoSizing = true;
      _FXSortFoldersFirst = true;
    };

    loginwindow.GuestEnabled = false;

    # Local preferences only. Keep installation manual on the Studio.
    SoftwareUpdate.AutomaticallyInstallMacOSUpdates = travel;
    CustomSystemPreferences."/Library/Preferences/com.apple.SoftwareUpdate" = lib.mkIf travel {
      AutomaticDownload = true;
      ConfigDataInstall = true;
      CriticalUpdateInstall = true;
    };
    # App Store updates, Xcode above all. The macOS upgrade had turned them off
    # (appstoreagent: "Forcing AutoUpdate setting to NO due to update from
    # previous version", travel Mac, 2026-12-21).
    CustomSystemPreferences."/Library/Preferences/com.apple.commerce" = lib.mkIf travel {
      AutoUpdate = true;
    };

    # No `screensaver` block. askForPassword/askForPasswordDelay are not what
    # macOS 27 reads: on 2026-10-06 the domain held askForPasswordDelay = 60
    # while `sysadminctl -screenLock status` reported "screenLock delay is 300
    # seconds". The real setting lives behind sysadminctl and needs the
    # user's password, so it cannot be declared here.

    screencapture = {
      location = "${local.homeDirectory}/Documents/Screenshots";
      target = "file";
    };

    WindowManager = {
      StandardHideWidgets = true;
      StageManagerHideWidgets = true;
    };

    # Crash dialogs stay on: the owner wants to see every crash. Declared
    # explicitly as macOS's default ("basic") because a 2026-11-09 activation
    # had stored DialogType = none, and removing a CustomUserPreferences entry
    # does not delete the stored key.
    CustomUserPreferences."com.apple.CrashReporter".DialogType = "basic";
    CustomUserPreferences.NSGlobalDomain.AppleLocale = lib.mkIf travel "en_US";

    # Seed the new login only. Replacing either array on later rebuilds
    # would remove languages and keyboards added in System Settings.
    CustomUserPreferences.NSGlobalDomain.AppleLanguages = lib.mkIf firstSetup [ "en-US" ];
    CustomUserPreferences."com.apple.HIToolbox".AppleEnabledInputSources = lib.mkIf firstSetup [
      {
        InputSourceKind = "Keyboard Layout";
        "KeyboardLayout ID" = 0;
        "KeyboardLayout Name" = "U.S.";
      }
      {
        InputSourceKind = "Non Keyboard Input Method";
        "Bundle ID" = "com.apple.CharacterPaletteIM";
      }
    ];
  };
}
