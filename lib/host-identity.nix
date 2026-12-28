let
  studioOnly = [
    "githubRunners"
    "ciRunnerVms"
    "releaseSockets"
    "repositoryAudit"
  ];
  check =
    host: local:
    if (local.host or "example-mac") != host then
      throw "local.nix does not match ${host} (an omitted host means example-mac)"
    else if host == "travel-mac" && builtins.any (name: builtins.hasAttr name local) studioOnly then
      throw "travel-mac local.nix must omit Studio-only fields: ${builtins.concatStringsSep ", " studioOnly}"
    else if (local.laptop or false) && (local.homeVpn or null) != null then
      throw "The MacBook must omit homeVpn. The home tunnel belongs to the mini."
    else
      local;
in
rec {
  inherit check;
  # Vault names and IDs can refer to the same vault. Compare item IDs.
  connectItemId =
    reference:
    let
      match = builtins.match "op://[^/]+/([a-z0-9]{26})/[^/]+" reference;
    in
    if match == null then
      throw "Travel setup needs the Connect token reference to use an item ID"
    else
      builtins.head match;
  # Only flake checks and the public template use this example identity.
  # Never copy the Studio's token reference into a travel configuration.
  forTravel =
    studio:
    builtins.removeAttrs (check "example-mac" studio) studioOnly
    // {
      host = "travel-mac";
      onePassword = studio.onePassword // {
        inherit ((import ../local.example.nix).onePassword) connectReference;
      };
    };
  forTravelSetup =
    studio: reference: laptop:
    let
      # A laptop starts from the Studio's common settings. Never copy a
      # desktop's tunnel identity or power overrides onto it.
      travel =
        if laptop then
          builtins.removeAttrs (forTravel studio) [
            "homeVpn"
            "power"
          ]
          // {
            laptop = true;
          }
        else
          forTravel studio;
    in
    if
      builtins.match "op://[a-z0-9]{26}/[a-z0-9]{26}/access-token" reference == null
      || connectItemId reference == connectItemId studio.onePassword.connectReference
    then
      throw "Travel setup requires the travel Mac's own Connect token item"
    else
      travel
      // {
        onePassword = travel.onePassword // {
          connectReference = reference;
        };
      };
}
