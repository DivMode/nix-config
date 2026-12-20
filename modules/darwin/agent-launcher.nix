{
  lib,
  local,
  pkgs,
  ...
}:
let
  package = pkgs.callPackage ./agent-launcher/package.nix { };
  identifier = "org.nix-config.agent-launcher";
  directory = "/private/var/lib/nix-agent";
  launcher = "${directory}/nix-agent-launcher";

  # Home Manager's modules/launchd/default.nix (mutateConfig) runs /bin/sh,
  # waits for /nix/store, and execs Program followed by ProgramArguments.
  # Prepend the resident parent here, before Home Manager quotes the arguments.
  # Leave native applications (notably Herdr Server.app) their own identities.
  wrap =
    _: agent:
    let
      inherit (agent.config) Program ProgramArguments;
      args =
        lib.optional (Program != null) (toString Program)
        ++ lib.optionals (ProgramArguments != null) ProgramArguments;
    in
    if args != [ ] && lib.hasPrefix "/nix/store/" (lib.head args) then
      agent
      // {
        config = agent.config // {
          Program = launcher;
          ProgramArguments = args;
        };
      }
    else
      agent;

  profile = import ./mdm/privacy.nix {
    inherit
      lib
      pkgs
      local
      identifier
      launcher
      ;
  };
in
{
  home-manager.users.${local.user}.options.launchd.agents = lib.mkOption {
    apply = lib.mapAttrs wrap;
  };

  # Run as root before Home Manager loads the agents. The key never leaves
  # the private signing directory, even during first-time generation.
  system.activationScripts.launchd.text = lib.mkBefore ''
    (
      umask 077
      ${pkgs.coreutils}/bin/install -d -o root -g wheel -m 0755 ${directory}
      ${pkgs.coreutils}/bin/install -d -o root -g wheel -m 0700 ${directory}/signing
      cd ${directory}/signing
      PATH=${
        lib.makeBinPath [
          pkgs.openssl
          pkgs.rcodesign
        ]
      }:/usr/bin \
        ${package}/bin/install-agent ${lib.getExe package} ${launcher} ${identifier} ${profile}
    )
  '';

}
