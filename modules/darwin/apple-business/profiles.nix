{
  lib,
  pkgs,
}:
let
  inherit (import ../../../bootstrap/metadata.nix) identifier warp;
  bundle = warp.identifier;
  profile =
    name: id: outer: inner: payload:
    pkgs.writeText "${id}.mobileconfig" (
      lib.generators.toPlist { escape = true; } {
        PayloadType = "Configuration";
        PayloadScope = "System";
        PayloadVersion = 1;
        PayloadUUID = outer;
        PayloadIdentifier = id;
        PayloadDisplayName = name;
        PayloadContent = [
          (
            payload
            // {
              PayloadVersion = 1;
              PayloadUUID = inner;
              PayloadIdentifier = "${id}.settings";
            }
          )
        ];
      }
    );
in
{
  # Keep the original payload identities, with no connection settings.
  retired =
    profile "Travel setup" identifier "4A787F0D-C251-4093-90AB-7E6C2612AC23"
      "FFE99203-AD3F-47DE-BEFD-C5093848B190"
      {
        PayloadType = "com.apple.ManagedClient.preferences";
        PayloadContent.${identifier}.Forced = [ { mcx_preference_settings.SetupComplete = true; } ];
      };
  retiredWarp =
    profile "Travel network" "org.nix-config.warp" "86858F46-5148-4704-8051-71F70CDAD383"
      "8B236369-5430-4985-A587-2DC65DB10923"
      {
        PayloadType = "com.apple.ManagedClient.preferences";
        PayloadContent.${identifier}.Forced = [ { mcx_preference_settings.NetworkSetupComplete = true; } ];
      };
  # Only placeholders enter the store. The runner renders the two templates
  # in the protected state directory, immediately before OpenTofu runs.
  bootstrap =
    profile "Travel setup" identifier "4A787F0D-C251-4093-90AB-7E6C2612AC23"
      "FFE99203-AD3F-47DE-BEFD-C5093848B190"
      {
        PayloadType = "com.apple.ManagedClient.preferences";
        PayloadContent.${identifier}.Forced = [
          {
            mcx_preference_settings = {
              ConnectHost = "@ConnectHost@";
              ConnectFallbackHost = "@ConnectFallbackHost@";
              ConnectFallbackClientId = "@ConnectFallbackClientId@";
              ConnectFallbackClientSecret = "@ConnectFallbackClientSecret@";
              BootstrapToken = "@BootstrapToken@";
              VaultID = "@VaultID@";
              ItemID = "@ItemID@";
              Repository = "@Repository@";
              LauncherRequirement = "@REQUIREMENT@";
              # The travel blueprint's Mac. Host names are public flake
              # attributes; only the per-Mac mapping would be private.
              Host = "travel-mac";
              DataVolume = "internal";
            };
          }
        ];
      };
  warp =
    profile "Travel network" "org.nix-config.warp" "86858F46-5148-4704-8051-71F70CDAD383"
      "8B236369-5430-4985-A587-2DC65DB10923"
      {
        # Apple Business rejects the custom payload type com.cloudflare.warp
        # (400 INVALID_ARGUMENT "Unknown payload type", travel sync log,
        # 2026-12-21). Custom settings for that domain produce the same
        # /Library/Managed Preferences/com.cloudflare.warp.plist, as in
        # Cloudflare's Jamf "Application & Custom Settings" deployment.
        PayloadType = "com.apple.ManagedClient.preferences";
        PayloadContent."com.cloudflare.warp".Forced = [
          {
            mcx_preference_settings = {
              organization = "@organization@";
              auth_client_id = "@auth_client_id@";
              auth_client_secret = "@auth_client_secret@";
              service_mode = "warp";
              auto_connect = 0;
              switch_locked = true;
              onboarding = false;
            };
          }
        ];
      };
  notifications =
    profile "Travel network notifications" "org.nix-config.warp.notifications"
      "D03C2340-E022-4FA4-BBE6-12882D6C39D3"
      "8806A26E-C371-48DD-969C-CCC04F741004"
      {
        PayloadType = "com.apple.notificationsettings";
        NotificationSettings = [
          {
            BundleIdentifier = bundle;
            NotificationsEnabled = true;
            AlertType = 2;
          }
        ];
      };
  services =
    profile "Travel network background services" "org.nix-config.warp.services"
      "61572FB7-DD24-4F8F-AF5F-AA44F1BF38FB"
      "CCB8D071-2FB7-4723-92B1-6473A38AA068"
      {
        PayloadType = "com.apple.servicemanagement";
        Rules = [
          {
            RuleType = "TeamIdentifier";
            RuleValue = warp.teamIdentifier;
            Comment = "Travel network daemon and updater";
          }
        ];
      };
}
