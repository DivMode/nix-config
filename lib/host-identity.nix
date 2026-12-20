let
  studioOnly = [
    "githubRunners"
    "ciRunnerVms"
    "releaseSockets"
    "cloudflareTunnel"
  ];
  check =
    host: local:
    if (local.host or "example-mac") != host then
      throw "local.nix does not match ${host} (an omitted host means example-mac)"
    else if host == "travel-mac" && builtins.any (name: builtins.hasAttr name local) studioOnly then
      throw "travel-mac local.nix must omit Studio-only fields: ${builtins.concatStringsSep ", " studioOnly}"
    else
      local;
in
rec {
  inherit check;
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
    studio: reference:
    let
      travel = forTravel studio;
      # The Studio may name its vault while enrollment uses the vault ID.
      item = ref: builtins.match "op://[^/]+/([^/]+)/[^/]+" ref;
    in
    if
      builtins.match "op://[a-z0-9]{26}/[a-z0-9]{26}/access-token" reference == null
      || item reference == item studio.onePassword.connectReference
    then
      throw "Travel setup requires the mini's own Connect token item"
    else
      travel
      // {
        onePassword = travel.onePassword // {
          connectReference = reference;
        };
      };
}
