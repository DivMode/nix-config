let
  studioOnly = [
    "githubRunners"
    "ciRunnerVms"
    "releaseSockets"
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
  forTravel =
    studio: builtins.removeAttrs (check "example-mac" studio) studioOnly // { host = "travel-mac"; };
  forTravelSetup =
    studio: reference:
    let
      travel = forTravel studio;
    in
    if reference == "" then
      travel
    else
      travel
      // {
        onePassword = travel.onePassword // {
          connectReference = reference;
        };
      };
}
