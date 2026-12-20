{
  lib,
  pkgs,
  local,
  identifier,
  launcher,
}:
let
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

  # Designated requirements from codesign -d -r- (2026-12-19). install-agent
  # fills in the one machine-local requirement outside the Nix store.
  clients = [
    (client "path" launcher "@REQUIREMENT@")
    (client "path" "${local.homeDirectory}/.t3/runtime/launcher/t3"
      "identifier t3 and anchor apple generic and ${developerID "ARK85ZXQ4Z"}"
    )
    (bundle "com.raycast.macos" ''anchor apple generic and identifier "com.raycast.macos" and (certificate leaf[field.1.2.840.113635.100.6.1.9] /* exists */ or ${developerID "SY64MV22J9"})'')
    (signed "com.openai.codex" ''"2DC432GLL2"'')
    (signed "com.openai.sky.CUAService" ''"2DC432GLL2"'')
    (signed "com.FluidApp.app" "V4J43B279J")
    (bundle "io.github.divmode.baredeck" ''identifier "io.github.divmode.baredeck" and certificate root = H"a61be629062b9e8792895297391d234a3d21e95c"'')
    (bundle "com.google.Chrome" ''(identifier "com.google.Chrome" or identifier "com.google.Chrome.beta" or identifier "com.google.Chrome.dev" or identifier "com.google.Chrome.canary") and anchor apple generic and ${developerID "EQHXZ8M8AV"}'')
    # Playwright's ad-hoc chrome-headless-shell has only a cdhash and a versioned, user-writable cache path.
  ];
  # Camera and Microphone are deny-only.
  # ScreenCapture and ListenEvent allow denial or standard-user approval only.
  # AppleEvents needs an identified receiver. None is known.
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
in
pkgs.writeText "agent-privacy.plist" (
  lib.generators.toPlist { escape = true; } {
    PayloadType = "Configuration";
    PayloadVersion = 1;
    PayloadScope = "System";
    PayloadUUID = "E402DB46-F717-43A9-A708-94608903FF89";
    PayloadIdentifier = "${identifier}.privacy";
    PayloadDisplayName = "Local application privacy permissions";
    PayloadContent = [
      {
        PayloadType = "com.apple.TCC.configuration-profile-policy";
        PayloadVersion = 1;
        PayloadUUID = "E1A81DF5-88D4-4532-B3F7-105699A970B4";
        PayloadIdentifier = "${identifier}.privacy.files";
        PayloadDisplayName = "Local application privacy permissions";
        Services = lib.genAttrs services (_: clients);
      }
    ];
  }
)
