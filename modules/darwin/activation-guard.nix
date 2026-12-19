{
  config,
  lib,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  lock = "/var/run/nix-config-activation.lock";
  guard = pkgs.rustPlatform.buildRustPackage {
    pname = "nix-config-activation-guard";
    version = "0.1.0";
    src = ./activation-guard;
    cargoLock.lockFile = ./activation-guard/Cargo.lock;
    meta.mainProgram = "nix-config-activation-guard";
  };
in
{
  # Put the check at the entry point shared even by older checkouts.
  system.tools.darwin-rebuild.enable = false;
  environment.systemPackages = [
    (pkgs.linkFarm "darwin-rebuild" {
      "bin/darwin-rebuild" = shell.writeShellScript "darwin-rebuild" ''
        exec ${lib.getExe guard} ${lock} /run/current-system \
          ${config.nix.package}/bin/nix /usr/bin/curl \
          ${config.system.build.darwin-rebuild}/bin/darwin-rebuild "$@"
      '';
      # Keep nix-darwin's Zsh completion when replacing its executable.
      share = "${config.system.build.darwin-rebuild}/share";
    })
  ];
  environment.etc."nix-config/activation-guard".text = lock;
}
