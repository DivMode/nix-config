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
  client = IdentifierType: Identifier: CodeRequirement: {
    inherit IdentifierType Identifier CodeRequirement;
    Authorization = "Allow";
  };
  bundle = client "bundleID";
  developerID =
    team:
    "certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = ${team}";
  signed =
    id: team: bundle id ''identifier "${id}" and anchor apple generic and ${developerID team}'';
  t3 =
    client "path" "${local.homeDirectory}/.t3/runtime/launcher/t3"
      "identifier t3 and anchor apple generic and ${developerID "ARK85ZXQ4Z"}";
  computerUse = signed "com.openai.sky.CUAService" ''"2DC432GLL2"'';

  # Match the team ID quoting from codesign -d -r- (2026-12-19). install-agent
  # fills in the one machine-local requirement outside the Nix store.
  launcherClient = client "path" launcher "@REQUIREMENT@";
  clients = [
    launcherClient
    t3
    (signed "com.t3tools.t3code" "ARK85ZXQ4Z")
    (signed "com.mitchellh.ghostty" ''"24VZTF6M5V"'')
    (bundle "com.raycast.macos" ''anchor apple generic and identifier "com.raycast.macos" and (certificate leaf[field.1.2.840.113635.100.6.1.9] /* exists */ or ${developerID "SY64MV22J9"})'')
    (signed "com.openai.codex" ''"2DC432GLL2"'')
    computerUse
    (signed "com.FluidApp.app" "V4J43B279J")
    (bundle "io.github.divmode.baredeck" ''identifier "io.github.divmode.baredeck" and certificate root = H"a61be629062b9e8792895297391d234a3d21e95c"'')
    (bundle "com.google.Chrome" ''(identifier "com.google.Chrome" or identifier "com.google.Chrome.beta" or identifier "com.google.Chrome.dev" or identifier "com.google.Chrome.canary") and anchor apple generic and ${developerID "EQHXZ8M8AV"}'')
    # Playwright's ad-hoc chrome-headless-shell has only a cdhash and a versioned, user-writable cache path.
  ];
  # Travel grants these helpers the same services as the other clients.
  # The Studio limits them to Accessibility.
  helpers = [
    (signed "org.pqrs.Karabiner-Core-Service" "G43BCU2T37")
    (bundle "com.lujjjh.LinearMouse" ''anchor apple generic and identifier "com.lujjjh.LinearMouse" and (certificate leaf[field.1.2.840.113635.100.6.1.9] /* exists */ or ${developerID "C5686NKYJ7"})'')
    (bundle "cc.ffitch.shottr" ''anchor apple generic and identifier "cc.ffitch.shottr" and (certificate leaf[field.1.2.840.113635.100.6.1.9] /* exists */ or ${developerID ''"2Y683PRQWN"''})'')
  ];
  # First setup runs the Nix installer and the first activation before the
  # launcher above exists. macOS holds the program launchd starts responsible
  # for them. On 2026-12-22 UTC that was /bin/bash, with no grant: tccd
  # "Handling access request to kTCCServiceSystemPolicyAllFiles, from
  # Sub:{/bin/bash} ... Denied", then "System Policy: vifs deny(1)
  # file-write-create /private/etc/fstab". The setup package starts its job
  # through its own copy of the launcher instead.
  setup = client "path" metadata.launcher launcherClient.CodeRequirement;
  # Camera and Microphone are deny-only.
  # ScreenCapture and ListenEvent allow denial or standard-user approval only.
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
      {
        PayloadType = "com.apple.TCC.configuration-profile-policy";
        PayloadVersion = 1;
        PayloadUUID = "E1A81DF5-88D4-4532-B3F7-105699A970B4";
        PayloadIdentifier = "${identifier}.privacy.files";
        PayloadDisplayName = displayName;
        Services =
          lib.genAttrs services (
            service:
            clients ++ lib.optionals (travel || service == "Accessibility") helpers ++ lib.optional travel setup
          )
          // {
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
        PayloadType = "com.apple.notificationsettings";
        PayloadVersion = 1;
        PayloadUUID = "69EA173D-1084-4073-AD45-D0EFB22E5A76";
        PayloadIdentifier = "${identifier}.privacy.notifications";
        PayloadDisplayName = "Application notifications";
        NotificationSettings =
          map
            (BundleIdentifier: {
              inherit BundleIdentifier;
              NotificationsEnabled = true;
            })
            [
              "com.t3tools.t3code"
              "com.raycast.macos"
              "com.openai.codex"
              "com.FluidApp.app"
              "io.github.divmode.baredeck"
              "com.google.Chrome"
              "com.mitchellh.ghostty"
            ]
          ++ lib.optional travel {
            BundleIdentifier = warp.identifier;
            NotificationsEnabled = true;
            AlertType = 2;
          };
      }
      {
        PayloadType = "com.apple.servicemanagement";
        PayloadVersion = 1;
        PayloadUUID = "1DE479C6-3021-4C92-9954-107BC47C652B";
        PayloadIdentifier = "${identifier}.privacy.loginitems";
        PayloadDisplayName = "Managed login items";
        Rules = [
          (rule "LabelPrefix" "org.nixos." "nix-darwin launchd jobs")
          (rule "LabelPrefix" "org.nix-community.home." "Home Manager launchd agents")
          (rule "TeamIdentifier" "2DC432GLL2" "OpenAI")
          (rule "TeamIdentifier" "SY64MV22J9" "Raycast")
          (rule "TeamIdentifier" "V4J43B279J" "FluidVoice")
          (rule "TeamIdentifier" "EQHXZ8M8AV" "Google")
          (rule "TeamIdentifier" "ARK85ZXQ4Z" "T3 Code")
          (rule "TeamIdentifier" "24VZTF6M5V" "Ghostty")
          (rule "TeamIdentifier" "G43BCU2T37" "Karabiner-Elements")
          (rule "TeamIdentifier" "HUAQ24HBR6" "OrbStack and its privileged helper")
          (rule "TeamIdentifier" "C5686NKYJ7" "LinearMouse")
          (rule "TeamIdentifier" "2Y683PRQWN" "Shottr")
          (rule "TeamIdentifier" "2BUA8C4S2C" "1Password browser helper and launcher")
          (rule "BundleIdentifier" "io.github.divmode.baredeck" "BareDeck")
        ]
        ++ lib.optional travel (
          rule "TeamIdentifier" warp.teamIdentifier "Travel network daemon and updater"
        );
      }
      {
        PayloadType = "com.apple.system-extension-policy";
        PayloadVersion = 1;
        PayloadUUID = "48E865A2-E321-4751-9939-AAEFF5B607B6";
        PayloadIdentifier = "${identifier}.privacy.systemextensions";
        PayloadDisplayName = "Karabiner-Elements virtual HID device";
        AllowedSystemExtensions.G43BCU2T37 = [ "org.pqrs.Karabiner-DriverKit-VirtualHIDDevice" ];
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
        "Biometric"
        "Privacy"
        "Diagnostics"
        "iCloudDiagnostics"
        "Intelligence"
        "Siri"
        "AppStore"
        "Payment"
        "UpdateCompleted"
        "Welcome"
      ];
    };
  }
)
