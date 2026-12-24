{
  config,
  inputs,
  lib,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  lock = "/var/run/nix-config-activation.lock";
  guard = (import ../../lib/programs.nix { inherit inputs pkgs; }).activation-guard;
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
