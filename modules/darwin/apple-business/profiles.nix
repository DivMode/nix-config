# Apple accepts these custom domains inside com.apple.ManagedClient.preferences.
# Only the manual travel command fills the placeholders, outside the Nix store.
let
  inherit (import ../../../bootstrap/metadata.nix) identifier;
  forced = settings: { Forced = [ { mcx_preference_settings = settings; } ]; };
in
{
  ${identifier} = forced {
    ConnectHost = "@ConnectHost@";
    ConnectFallbackHost = "@ConnectFallbackHost@";
    ConnectFallbackClientId = "@ConnectFallbackClientId@";
    ConnectFallbackClientSecret = "@ConnectFallbackClientSecret@";
    TravelToken = "@TravelToken@";
    VaultID = "@VaultID@";
    ItemID = "@ItemID@";
    Repository = "@Repository@";
    Host = "travel-mac";
    DataVolume = "internal";
  };
  # Apple Business rejected com.cloudflare.warp as a standalone payload type
  # (400 INVALID_ARGUMENT "Unknown payload type", travel sync log, 2026-12-21).
  "com.cloudflare.warp" = forced {
    organization = "@organization@";
    auth_client_id = "@auth_client_id@";
    auth_client_secret = "@auth_client_secret@";
    service_mode = "warp";
    auto_connect = 0;
    switch_locked = true;
    onboarding = false;
  };
}
