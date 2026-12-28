{
  lib,
  pkgs,
  local,
  identifier,
  launcher,
  travel,
  enrollment ? { },
}:
let
  metadata = import ../../../bootstrap/metadata.nix;
  inherit (metadata) warp;
  displayName = "Local application permissions";
  apps = import ./apps.nix { inherit lib; };
  inherit (apps) client developerID;
  # The mini uses DisplayLink only for USB video. Keep it out of the shared
  # grants, including Full Disk Access. The travel rules below cover it.
  inherit (apps.casks) displaylink;
  # Cloudflare One runs only on the travel Mac. Its alert style and background
  # jobs are added there below.
  shared =
    lib.filter (app: app != null) (lib.attrValues (removeAttrs apps.casks [ "displaylink" ]))
    ++ lib.attrValues (removeAttrs apps.others [ "warp" ]);
  installed = shared ++ [ apps.others.warp ];
  # A grant checks who signed an app's main program, not the files beside it, so
  # Acrobat gets one only on the travel Mac, where setup installs it fresh from
  # the cask.
  granted = if travel then installed else lib.remove apps.casks.adobe-acrobat-pro installed;

  t3 =
    client "path" "${local.homeDirectory}/.t3/runtime/launcher/t3"
      "identifier t3 and anchor apple generic and ${developerID "ARK85ZXQ4Z"}";
  computerUse = lib.findFirst (
    c: c.Identifier == "com.openai.sky.CUAService"
  ) null apps.casks.chatgpt.clients;

  # install-agent fills in the one machine-local requirement outside the Nix
  # store.
  launcherClient = client "path" launcher "@REQUIREMENT@";
  # The launcher comes first in the common grants.
  # Playwright's ad-hoc chrome-headless-shell stays out: it has only a cdhash
  # and a versioned, user-writable cache path.
  clients = [
    launcherClient
    t3
  ]
  ++ lib.concatMap (app: app.clients) granted;
  # First setup runs the Nix installer and the first activation before the
  # launcher above exists. macOS holds the program launchd starts responsible
  # for them. On 2026-12-22 UTC that was /bin/bash, with no grant: tccd
  # "Handling access request to kTCCServiceSystemPolicyAllFiles, from
  # Sub:{/bin/bash} ... Denied", then "System Policy: vifs deny(1)
  # file-write-create /private/etc/fstab". The setup package starts its job
  # through its own copy of the launcher instead.
  setup = client "path" metadata.launcher launcherClient.CodeRequirement;
  everyApp = clients ++ lib.optional travel setup;
  # Only a person can turn these two on. Without this, the switch in System
  # Settings also asks for the password, of an administrator too, and
  # ../authorization-rights.nix does not help: the box wants
  # com.apple.DiskManagement.reserveKEK as well, which that leaves alone (a test
  # Mac, 2026-12-23). With this it asks nobody: in macOS 27.0.1 its program
  # (SecurityPrivacyExtension) goes to performWithAuthentication only for an app
  # without it. Not yet seen on an enrolled Mac.
  switchable = app: app // { Authorization = "AllowStandardUserToSetSystemService"; };
  # Camera and Microphone are deny-only.
  # apple/device-management release 27.3, mdm/profiles/com.apple.TCC.configuration-profile-policy.yaml
  # marks only Accessibility, BluetoothAlways, Camera, Microphone and
  # SpeechRecognition deprecated in macOS 27. AppleEvents and SystemPolicyAllFiles remain.
  services = [
    "SystemPolicyAllFiles"
    "SystemPolicyAppBundles"
    "SystemPolicyAppData"
    "SystemPolicyDesktopFolder"
    "SystemPolicyDocumentsFolder"
    "SystemPolicyDownloadsFolder"
    "SystemPolicyNetworkVolumes"
    "SystemPolicyRemovableVolumes"
    "SystemPolicySysAdminFiles"
    "AddressBook"
    "Calendar"
    "Reminders"
    "Photos"
    "MediaLibrary"
    "FileProviderPresence"
    "PostEvent"
    # Deprecated in macOS 27, still accepted for unsupervised enrollment.
    "SpeechRecognition"
    "Accessibility"
    "BluetoothAlways"
  ];

  rule = RuleType: RuleValue: Comment: {
    inherit RuleType RuleValue Comment;
  };
  preferences = uuid: suffix: name: domain: settings: {
    PayloadType = "com.apple.ManagedClient.preferences";
    PayloadVersion = 1;
    PayloadUUID = uuid;
    PayloadIdentifier = "${identifier}.privacy.${suffix}";
    PayloadDisplayName = name;
    PayloadContent.${domain} = settings;
  };
in
pkgs.writeText "agent-privacy.plist" (
  lib.generators.toPlist { escape = true; } {
    PayloadType = "Configuration";
    PayloadVersion = 1;
    PayloadScope = "System";
    PayloadUUID = "E402DB46-F717-43A9-A708-94608903FF89";
    PayloadIdentifier = "${identifier}.privacy";
    PayloadDisplayName = displayName;
    PayloadContent = [
      # First, so that the alerts it turns off are off before the grants cause
      # them. That macOS applies payloads in this order is a guess.
      {
        PayloadType = "com.apple.notificationsettings";
        PayloadVersion = 1;
        PayloadUUID = "69EA173D-1084-4073-AD45-D0EFB22E5A76";
        PayloadIdentifier = "${identifier}.privacy.notifications";
        PayloadDisplayName = "Application notifications";
        NotificationSettings =
          map (BundleIdentifier: {
            inherit BundleIdentifier;
            NotificationsEnabled = true;
          }) (lib.concatMap (app: app.notifications) (shared ++ lib.optional travel displaylink))
          # By 2026-12-22 the travel Mac had shown its owner 53 alerts from tccd
          # ("Device Control and Data Access Added", one per app with
          # Accessibility below) and 6 about background software. Those report
          # what this profile allows and need no answer. The cost: macOS's
          # texts suggest that tccd also announces an app it blocked, and that
          # would then go unseen. macOS obeys the setting for
          # BTMNotificationAgent: on 2026-12-22 the travel Mac kept its next
          # notice off the screen (usernoted: "Ignoring … not visible"). For
          # tccd that is unproven, and a vendor says it does not
          # (../../../docs/operations/mdm.md).
          ++
            map
              (BundleIdentifier: {
                inherit BundleIdentifier;
                NotificationsEnabled = false;
              })
              [
                "com.apple.BTMNotificationAgent"
                "com.apple.tccd"
              ]
          ++ lib.optional travel {
            BundleIdentifier = warp.identifier;
            NotificationsEnabled = true;
            AlertType = 2;
          };
      }
      {
        PayloadType = "com.apple.TCC.configuration-profile-policy";
        PayloadVersion = 1;
        PayloadUUID = "E1A81DF5-88D4-4532-B3F7-105699A970B4";
        PayloadIdentifier = "${identifier}.privacy.files";
        PayloadDisplayName = displayName;
        Services = lib.genAttrs services (_: everyApp) // {
          ListenEvent = map switchable everyApp;
          # Apple's ScreenCapture payload lets the user consent without an
          # admin password. It cannot turn recording on for DisplayLink.
          ScreenCapture = map switchable (everyApp ++ lib.optionals travel displaylink.clients);
          # tccd TCCAccessRequestIndirect, 2026-12-20 00:50:58 HST: the T3
          # launcher was denied Apple Events to SkyComputerUseService.
          # https://developer.apple.com/documentation/devicemanagement/privacypreferencespolicycontrol/services-data.dictionary
          # https://developer.apple.com/documentation/devicemanagement/privacypreferencespolicycontrol/services-data.dictionary/identity
          AppleEvents = [
            (
              t3
              // {
                AEReceiverIdentifier = computerUse.Identifier;
                AEReceiverIdentifierType = computerUse.IdentifierType;
                AEReceiverCodeRequirement = computerUse.CodeRequirement;
              }
            )
          ];
        };
      }
      (
        {
          PayloadType = "com.apple.applicationaccess";
          PayloadVersion = 1;
          PayloadUUID = "D35327C9-AA22-428F-B8E2-EC7D326E1B43";
          PayloadIdentifier = "${identifier}.privacy.screencapture";
          PayloadDisplayName = "Screen capture alert";
          forceBypassScreenCaptureAlert = true;
        }
        // lib.optionalAttrs travel {
          allowAssistant = false;
          allowAppleIntelligenceReport = false;
          allowDiagnosticSubmission = false;
          # Restrictions for apps on an already enrolled Mac. Skipping the
          # Intelligence pane below only affects setup still ahead of it.
          allowExternalIntelligenceIntegrations = false;
          allowGenmoji = false;
          allowImagePlayground = false;
          allowMailSmartReplies = false;
          allowMailSummary = false;
          allowNotesTranscription = false;
          allowNotesTranscriptionSummary = false;
          allowSafariSummary = false;
          allowWritingTools = false;
        }
      )
      {
        PayloadType = "com.apple.servicemanagement";
        PayloadVersion = 1;
        PayloadUUID = "1DE479C6-3021-4C92-9954-107BC47C652B";
        PayloadIdentifier = "${identifier}.privacy.loginitems";
        PayloadDisplayName = "Managed login items";
        # A team rule covers every login item, helper and daemon it signs.
        Rules = [
          (rule "LabelPrefix" "org.nixos." "nix-darwin launchd jobs")
          (rule "LabelPrefix" "org.nix-community.home." "Home Manager launchd agents")
          # Its label is kache's own (../../home/caches.nix).
          (rule "Label" "ninja.kunobi.kache" "Rust build cache")
        ]
        ++ map (
          app:
          if app.team == null then
            rule "BundleIdentifier" (lib.head app.clients).Identifier app.name
          else
            rule "TeamIdentifier" app.team app.name
        ) shared
        ++ lib.optionals travel [
          (rule "TeamIdentifier" warp.teamIdentifier "Travel network daemon and updater")
          (
            (rule "BundleIdentifierPrefix" "com.displaylink." displaylink.name)
            // {
              TeamIdentifier = displaylink.team;
            }
          )
        ];
      }
      {
        PayloadType = "com.apple.system-extension-policy";
        PayloadVersion = 1;
        PayloadUUID = "48E865A2-E321-4751-9939-AAEFF5B607B6";
        PayloadIdentifier = "${identifier}.privacy.systemextensions";
        PayloadDisplayName = "System extensions";
        AllowedSystemExtensions = lib.listToAttrs (
          map (app: lib.nameValuePair app.team app.systemExtensions) (
            lib.filter (app: app.systemExtensions != [ ]) installed
          )
        );
      }
    ]
    # On the first enrollment only the launcher plist appeared on disk.
    # Keep one profile, with a distinct payload for each preference domain.
    ++ lib.optional travel (
      preferences "67927E84-9CC5-48ED-B9C3-18A895DA2B76" "delivery" "Launcher settings"
        "${identifier}.privacy"
        {
          Forced = [
            {
              mcx_preference_settings = {
                LauncherRequirement = launcherClient.CodeRequirement;
                ExpectedLogin = local.user;
              };
            }
          ];
        }
    )
    # Unlike the file ../chrome.nix writes on the Studio, a profile's settings
    # belong to macOS, so this policy may force-install the extensions.
    ++ lib.optional travel (
      preferences "5F3C6C0E-8E0B-4B0C-9C57-2D7F6B1E4A93" "chrome" "Google Chrome" "com.google.Chrome" {
        Forced = [ { mcx_preference_settings = (import ../chrome-policy.nix).managed; } ];
      }
    )
    # Raycast keeps its hotkeys in an encrypted database, but reads these two
    # from a profile, once, at its first launch after the profile arrives: no
    # welcome screens, and Command-Space opens Raycast unless its hotkey was
    # already changed (manual.raycast.com/enterprise/mdm-deployment). The page is
    # written for company plans; on 2026-12-22 both worked on the travel Mac
    # without one.
    ++ lib.optional travel (
      preferences "F30BF971-4FDC-44D8-B607-639E465C7AA8" "raycast" "Raycast" "com.raycast.macos" {
        Forced = [
          {
            mcx_preference_settings = {
              SkipInitialSetup = true;
              ReplaceDefaultLauncher = true;
            };
          }
        ];
      }
    )
    ++ lib.optionals (travel && enrollment != { }) [
      (preferences "D96781EC-0930-4AAC-B3BC-6380545AC9BA" "bootstrap" "Setup settings" metadata.identifier
        enrollment.${metadata.identifier}
      )
      (preferences "A1C53A3F-B726-4337-A5A7-0A275F925001" "warp" "Cloudflare One settings"
        "com.cloudflare.warp"
        enrollment."com.cloudflare.warp"
      )
    ]
    ++ lib.optional travel {
      # ../power.nix applies only after the first activation. Until then the
      # Mac kept the default one-minute sleep timer and dropped off the network
      # throughout setup (pmset -g custom and -g log, 2026-12-22 UTC).
      # https://github.com/apple/device-management/blob/release/mdm/profiles/com.apple.MCX(EnergySaver).yaml
      PayloadType = "com.apple.MCX";
      PayloadVersion = 1;
      PayloadUUID = "804815E9-A3DF-4550-B13C-3AC1CD31D77C";
      PayloadIdentifier = "${identifier}.privacy.energy";
      PayloadDisplayName = "Energy Saver";
      # Minutes, with 0 for never. Keep equal to power.sleep in ../power.nix.
      "com.apple.EnergySaver.desktop.ACPower" = {
        "System Sleep Timer" = 0;
        "Disk Sleep Timer" = 0;
        "Display Sleep Timer" = 30;
      };
    }
    ++ lib.optional travel {
      PayloadType = "com.apple.SetupAssistant.managed";
      PayloadVersion = 1;
      PayloadUUID = "8B16FBD8-AF8D-4D42-9A2B-53D1E05AD8C1";
      PayloadIdentifier = "${identifier}.privacy.setupassistant";
      PayloadDisplayName = "Setup Assistant";
      # macOS 15+. Panes shown before enrollment can still appear.
      # Location is left out on purpose. Skipping it brings up Apple's time zone
      # screen, which nothing can skip: docs/operations/mdm.md.
      # https://github.com/apple/device-management/blob/release/other/skipkeys.yaml
      SkipSetupItems = [
        "Restore" # Request no migration. macOS 15.4+ still shows the transfer pane.
        "TapToSetup"
        "Keyboard"
        "TermsOfAddress"
        "Accessibility" # Additional users only.
        "Appearance"
        "Wallpaper" # macOS 14.1–15.
        "OSShowcase" # macOS 26.1–26.
        "LiquidGlass" # macOS 27+.
        "AppleID"
        "iCloudStorage"
        "EnableLockdownMode"
        "FileVault" # Apple's own configuration should turn it on: ../apple-business/configuration.nix.
        "Biometric"
        "Privacy"
        "Diagnostics"
        "iCloudDiagnostics"
        "Intelligence"
        "Siri"
        "TOS"
        "SoftwareUpdate" # ../macos-defaults.nix turns automatic updates on.
        "AppStore"
        "Payment"
        "ScreenTime" # Stays off: no profile can turn it on.
        "UpdateCompleted"
        "Welcome"
      ];
    };
  }
)
