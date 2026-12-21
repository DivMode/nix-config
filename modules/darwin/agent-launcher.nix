{
  config,
  host,
  lib,
  local,
  pkgs,
  unattended,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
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

  profile =
    travel: enrollment:
    import ./mdm/privacy.nix {
      inherit
        travel
        enrollment
        lib
        pkgs
        local
        identifier
        launcher
        ;
    };
in
{
  # Only Apple Business needs the travel enrollment placeholders.
  # The Studio uses its own locally rendered profile.
  system.build.agentPrivacy = {
    inherit identifier;
    profile = profile true (import ./apple-business/profiles.nix);
    installed = "${directory}/signing/privacy.mobileconfig";
  };
  environment.systemPackages = lib.optional (host == "example-mac") (
    shell.writeShellApplication {
      name = "nix-config-issue-travel-launcher";
      runtimeInputs = [
        pkgs.openssl
        pkgs.jq
      ];
      text = ''
        umask 077
        [[ $# == 2 && -n $1 && -n $2 ]] || {
          echo 'usage: nix-config-issue-travel-launcher VAULT TITLE' >&2
          exit 2
        }
        exec ${package}/bin/install-agent issue "$1" "$2"
      '';
    }
  );
  assertions = lib.optional (host == "travel-mac") {
    assertion = builtins.isString reference && builtins.match "op://[^/]+/[^/]+" reference != null;
    message = "travel-mac requires onePassword.travelLauncherReference for its preissued launcher identity before the first switch.";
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
        trap 'rm -f identity.new certificate.pem certificate.pub identity.pub' EXIT
        read_field() {
          ${pkgs.python3}/bin/python3 -I ${../../scripts}/onepassword-connect-read.py \
            ${lib.escapeShellArg connectEnv} ${lib.escapeShellArg reference}"/$1"
        }
        read_field certificate > certificate.pem || exit 1
        ${lib.optionalString unattended ''
          # Check the actual certificate selected by the restored settings
          # before committing a new key or allowing Home Manager to start.
          PATH=${lib.makeBinPath [ pkgs.openssl ]} \
            ${package}/bin/install-agent check-delivery certificate.pem ${identifier} \
              "/Library/Managed Preferences/${identifier}.privacy.plist" || exit 1
        ''}
        if [[ -e identity.pem ]]; then
          PATH=${lib.makeBinPath [ pkgs.openssl ]} \
            ${package}/bin/install-agent check-certificate certificate.pem || exit 1
        else
          cat certificate.pem > identity.new || exit 1
          printf '\n' >> identity.new
          read_field private_key >> identity.new || exit 1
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
        ${package}/bin/install-agent ${lib.getExe package} ${launcher} ${identifier} ${profile preissued { }}
    )
  '';

}
