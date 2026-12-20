{
  config,
  host,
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
  reference = local.onePassword.travelLauncherReference or null;
  preissued = host == "travel-mac" && reference != null;
  connectEnv = config.home-manager.users.${local.user}.nixConfig.secrets.onePassword.connect.envPath;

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
  # The same template and identifier, but the mini's certificate must be
  # known before enrollment. The Studio never shares its local signing key.
  system.build.travelPrivacy = { inherit profile identifier; };
  assertions = lib.optional preissued {
    assertion = builtins.match "op://[^/]+/[^/]+" reference != null;
    message = "travelLauncherReference must be a Connect item reference.";
  };
  home-manager.users.${local.user}.options.launchd.agents = lib.mkOption {
    apply = lib.mapAttrs wrap;
  };

  # Run as root before Home Manager loads the agents.
  system.activationScripts.launchd.text = lib.mkBefore ''
    (
      umask 077
      ${pkgs.coreutils}/bin/install -d -o root -g wheel -m 0755 ${directory}
      ${pkgs.coreutils}/bin/install -d -o root -g wheel -m 0700 ${directory}/signing
      cd ${directory}/signing
      ${lib.optionalString preissued ''
        if [[ ! -e identity.pem ]]; then
          trap 'rm -f identity.new certificate.pub identity.pub' EXIT
          for field in certificate private_key; do
            ${pkgs.python3}/bin/python3 -I ${../../scripts}/onepassword-connect-read.py \
              ${lib.escapeShellArg connectEnv} ${lib.escapeShellArg reference}"/$field" || exit 1
            printf '\n'
          done > identity.new
          # Never publish half a rotation or replace an existing identity.
          ${pkgs.openssl}/bin/openssl x509 -in identity.new -pubkey -noout > certificate.pub || exit 1
          ${pkgs.openssl}/bin/openssl pkey -in identity.new -passin pass: -pubout > identity.pub || exit 1
          cmp certificate.pub identity.pub || exit 1
          mv identity.new identity.pem || exit 1
        fi
      ''}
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
