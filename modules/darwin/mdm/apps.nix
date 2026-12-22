# Every macOS app this repository installs, with the identities macOS knows it by.
# ./privacy.nix gives each identity every permission a profile can grant, and
# ../homebrew.nix refuses to build while a declared cask has no entry here.
#
# To add an app, install it and read its signature:
#
#   codesign -d -r- "/Applications/Example.app"
#
# List its bundle identifier under the form that command prints: `signed` when
# the identifier comes first, `xcode` when it follows "anchor apple generic".
# The app itself comes first. Give a helper its own line when macOS can hold it
# responsible for itself: a login item, a launchd job, an app opened on its own,
# or one with its own privacy usage strings. Other helpers inherit the app's
# permissions.
{ lib }:
let
  metadata = import ../../../bootstrap/metadata.nix;

  # codesign quotes a team that starts with a digit.
  quoted = team: if builtins.match "[0-9].*" team == null then team else ''"${team}"'';
  developerID =
    team:
    "certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = ${quoted team}";
  client = IdentifierType: Identifier: CodeRequirement: {
    inherit IdentifierType Identifier CodeRequirement;
    Authorization = "Allow";
  };
  bundle = client "bundleID";
  signedBy =
    team: id: bundle id ''identifier "${id}" and anchor apple generic and ${developerID team}'';
  # Also accepts the same app from the Mac App Store.
  xcodeSignedBy =
    team: id:
    bundle id ''anchor apple generic and identifier "${id}" and (certificate leaf[field.1.2.840.113635.100.6.1.9] /* exists */ or ${developerID team})'';

  app =
    {
      name,
      team ? null,
      # Where the cask puts the app that the first client identifies.
      path ? null,
      custom ? [ ],
      signed ? [ ],
      xcode ? [ ],
      # Helpers that post notifications under their own identifier.
      notifiers ? [ ],
      systemExtensions ? [ ],
    }:
    {
      inherit
        name
        team
        path
        systemExtensions
        ;
      clients = custom ++ map (signedBy team) signed ++ map (xcodeSignedBy team) xcode;
      notifications = [
        (lib.head (map (c: c.Identifier) custom ++ signed ++ xcode))
      ]
      ++ notifiers;
    };
in
{
  inherit client developerID;

  # Keyed by the name each cask is declared under. null marks a cask that
  # installs no app.
  casks = {
    google-chrome = app {
      name = "Google Chrome";
      team = "EQHXZ8M8AV";
      path = "/Applications/Google Chrome.app";
      custom = [
        (bundle "com.google.Chrome" ''(identifier "com.google.Chrome" or identifier "com.google.Chrome.beta" or identifier "com.google.Chrome.dev" or identifier "com.google.Chrome.canary") and anchor apple generic and ${developerID "EQHXZ8M8AV"}'')
      ];
      signed = [ "com.google.GoogleUpdater" ];
      notifiers = [
        "com.google.Chrome.framework.AlertNotificationService"
        # Gmail, which ../chrome.nix installs. Chrome signs it ad hoc on this
        # Mac, so no permission can name it, but a notification rule needs only
        # the identifier.
        "com.google.Chrome.app.fmgjjmmmlfnkbppncabfkddbjimcfncm"
      ];
    };
    chatgpt = app {
      name = "ChatGPT";
      team = "2DC432GLL2";
      path = "/Applications/ChatGPT.app";
      signed = [
        "com.openai.codex"
        "com.openai.sky.CUAService"
        "com.openai.sky.app"
        "com.openai.sky.dive"
        "com.openai.sky.dive.agent"
      ];
      notifiers = [ "com.openai.codex.framework.AlertNotificationService" ];
    };
    raycast = app {
      name = "Raycast";
      team = "SY64MV22J9";
      path = "/Applications/Raycast.app";
      xcode = [ "com.raycast.macos" ];
    };
    orbstack = app {
      name = "OrbStack";
      team = "HUAQ24HBR6";
      path = "/Applications/OrbStack.app";
      xcode = [
        "dev.kdrag0n.MacVirt"
        "dev.kdrag0n.MacVirt.vmgr"
      ];
    };
    t3-code = app {
      name = "T3 Code";
      team = "ARK85ZXQ4Z";
      path = "/Applications/T3 Code (Beta).app";
      signed = [ "com.t3tools.t3code" ];
    };
    # Signed by its own certificate, not by an Apple developer team.
    "divmode/tap/baredeck" = app {
      name = "BareDeck";
      path = "/Applications/BareDeck.app";
      custom = [
        (bundle "io.github.divmode.baredeck" ''identifier "io.github.divmode.baredeck" and certificate root = H"a61be629062b9e8792895297391d234a3d21e95c"'')
      ];
    };
    deepseek-harness = app {
      name = "DeepSeek Harness";
      team = "NAN929V4UM";
      path = "/Applications/DeepSeek Harness.app";
      signed = [
        "com.deepseek.dsh"
        "com.deepseek.harness.computer-use"
      ];
    };
    fluidvoice = app {
      name = "FluidVoice";
      team = "V4J43B279J";
      path = "/Applications/FluidVoice.app";
      signed = [ "com.FluidApp.app" ];
    };
    karabiner-elements = app {
      name = "Karabiner-Elements";
      team = "G43BCU2T37";
      path = "/Applications/Karabiner-Elements.app";
      signed = [
        "org.pqrs.Karabiner-Elements.Settings"
        "org.pqrs.Karabiner-EventViewer"
        "org.pqrs.Karabiner-Core-Service"
        "org.pqrs.Karabiner-Console-User-Server"
        "org.pqrs.Karabiner-MultitouchExtension"
        "org.pqrs.Karabiner-VirtualHIDDevice-Daemon"
      ];
      systemExtensions = [ "org.pqrs.Karabiner-DriverKit-VirtualHIDDevice" ];
    };
    linearmouse = app {
      name = "LinearMouse";
      team = "C5686NKYJ7";
      path = "/Applications/LinearMouse.app";
      xcode = [ "com.lujjjh.LinearMouse" ];
    };
    iina = app {
      name = "IINA";
      team = "67CQ77V27R";
      path = "/Applications/IINA.app";
      xcode = [ "com.colliderli.iina" ];
    };
    calibre = app {
      name = "calibre";
      team = "NTY7FVCEKP";
      path = "/Applications/calibre.app";
      signed = [
        "net.kovidgoyal.calibre"
        "com.calibre-ebook.ebook-viewer"
        "com.calibre-ebook.ebook-edit"
      ];
    };
    blender = app {
      name = "Blender";
      team = "68UA947AUU";
      path = "/Applications/Blender.app";
      signed = [ "org.blenderfoundation.blender" ];
    };
    obsidian = app {
      name = "Obsidian";
      team = "6JSW4SJWN9";
      path = "/Applications/Obsidian.app";
      signed = [ "md.obsidian" ];
    };
    keka = app {
      name = "Keka";
      team = "4FG648TM2A";
      path = "/Applications/Keka.app";
      xcode = [ "com.aone.keka" ];
    };
    shottr = app {
      name = "Shottr";
      team = "2Y683PRQWN";
      path = "/Applications/Shottr.app";
      xcode = [ "cc.ffitch.shottr" ];
    };
    # Adobe's own requirement names only its team, so these are narrower. Its
    # update helper stays out: ../adobe-updates.nix keeps it from running.
    adobe-acrobat-pro = app {
      name = "Adobe Acrobat";
      team = "JQ525L2MZD";
      path = "/Applications/Adobe Acrobat DC/Adobe Acrobat.app";
      xcode = [
        "com.adobe.Acrobat.Pro"
        "com.adobe.distiller"
      ];
    };
    "1password" = app {
      name = "1Password";
      team = "2BUA8C4S2C";
      path = "/Applications/1Password.app";
      xcode = [
        "com.1password.1password"
        "2BUA8C4S2C.com.1password.browser-helper"
        "com.1password.1password-launcher"
      ];
    };
    # The `op` command only.
    "1password-cli" = null;
    unifi-identity-endpoint = app {
      name = "UniFi Endpoint";
      team = "4P645293E8";
      path = "/Applications/UniFi Endpoint.app";
      signed = [
        "com.ui.uid.standard-desktop"
        "com.ui.uid.remote-desktop.daemon"
        "com.ui.uid.remote-desktop.agent"
        "com.ui.uid.remote-desktop.indicator"
      ];
      xcode = [ "com.ui.uid.drive-desktop" ];
      systemExtensions = [ "com.ui.uid.standard-desktop.network-extension" ];
    };
  };

  # Installed some other way than a cask.
  others = {
    # ../../home/terminal.nix
    ghostty = app {
      name = "Ghostty";
      team = "24VZTF6M5V";
      signed = [ "com.mitchellh.ghostty" ];
    };
    # ../../home/omlx.nix
    omlx = app {
      name = "oMLX";
      team = "PSK5Q5T46L";
      signed = [ "app.omlx" ];
    };
    # ../xcode.nix, with the tools Xcode opens as apps of their own.
    xcode = app {
      name = "Xcode";
      team = "59GAB85EFG";
      custom = [
        (bundle "com.apple.dt.Xcode" ''(anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9] /* exists */ or anchor apple generic and ${developerID "59GAB85EFG"}) and identifier "com.apple.dt.Xcode"'')
      ]
      ++ map (id: bundle id ''identifier "${id}" and anchor apple'') [
        "com.apple.dt.Instruments"
        "com.apple.dt.Devices"
        "com.apple.CreateML"
        "com.apple.FileMerge"
        "com.apple.IconComposer"
        "com.apple.AccessibilityInspector"
      ];
    };
    # Apple Business installs these two during setup (../../../bootstrap).
    dialog = app {
      name = "swiftDialog";
      team = metadata.dialog.teamIdentifier;
      xcode = [ metadata.dialog.identifier ];
      notifiers = [
        "au.csiro.dialog.notifier.alert"
        "au.csiro.dialog.notifier.banner"
      ];
    };
    warp = app {
      name = "Cloudflare One";
      team = metadata.warp.teamIdentifier;
      xcode = [ metadata.warp.identifier ];
      systemExtensions = [ "com.cloudflare.warp.PacketTunnel" ];
    };
    # Herdr Server (../../home/herdr/server-app.nix) stays out. Activation signs
    # it ad hoc, so it has no team, and its only requirement would be the hash
    # of one build.
  };
}
