# The programs a new Mac would otherwise compile. .github/workflows/nix-cache.yml
# builds each one and publishes it, so that the Mac downloads it instead
# (./binary-caches.nix). Everything here is public: local.nix is not an input,
# and must not become one.
#
# Add a compiled program here and have its module read it from here. One that is
# missing still works, but a new Mac then compiles it, and downloads a compiler
# for that.
{ inputs, pkgs }:
let
  rust =
    pname: src: extra:
    pkgs.rustPlatform.buildRustPackage (
      {
        inherit pname src;
        version = "0.1.0";
        cargoLock.lockFile = src + "/Cargo.lock";
        meta.mainProgram = pname;
      }
      // extra
    );
in
{
  inherit (import ./shell.nix { inherit pkgs; }) bash bashInteractive;
  inherit
    (import ../modules/home/herdr/plugins.nix {
      inherit (pkgs) lib;
      inherit pkgs;
    })
    herdr-spreader
    ;
  activation-guard = rust "nix-config-activation-guard" ../modules/darwin/activation-guard { };
  agent-launcher = pkgs.callPackage ../modules/darwin/agent-launcher/package.nix { };
  authorization-rights =
    rust "nix-config-authorization-rights" ../modules/darwin/authorization-rights
      { };
  claude-goal = import ../ai/hooks/goal.nix { inherit pkgs; };
  g502-onboard = rust "g502-onboard" ../modules/home/g502-onboard { };
  membrake = import ./membrake.nix { inherit inputs pkgs; };
  pstack-contract = rust "pstack-contract" ../ai/pstack/contract { };
  t3-ensure-project = rust "t3-ensure-project" ../modules/home/t3-ensure-project {
    # The clone tests run real git against local repositories.
    nativeCheckInputs = [ pkgs.git ];
  };
}
