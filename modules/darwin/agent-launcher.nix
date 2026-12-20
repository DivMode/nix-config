{
  config,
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
  jobs = lib.filterAttrs (
    _: agent: agent.enable && agent.config.Program == launcher
  ) config.home-manager.users.${local.user}.launchd.agents;
  commands = pkgs.writeText "agent-commands.json" (
    builtins.toJSON (lib.mapAttrsToList (_: agent: agent.config.ProgramArguments) jobs)
  );

  # Only the public template enters the store. The installer substitutes the
  # actual designated requirement and leaves delivery to the machine's MDM.
  profile = pkgs.writeText "agent-privacy.plist" (
    lib.generators.toPlist { escape = true; } {
      PayloadType = "Configuration";
      PayloadVersion = 1;
      PayloadScope = "System";
      PayloadUUID = "E402DB46-F717-43A9-A708-94608903FF89";
      PayloadIdentifier = "${identifier}.privacy";
      PayloadDisplayName = "Nix launch agent file access";
      PayloadContent = [
        {
          PayloadType = "com.apple.TCC.configuration-profile-policy";
          PayloadVersion = 1;
          PayloadUUID = "E1A81DF5-88D4-4532-B3F7-105699A970B4";
          PayloadIdentifier = "${identifier}.privacy.files";
          PayloadDisplayName = "Nix launch agent file access";
          Services =
            lib.genAttrs
              [
                "SystemPolicyAllFiles"
                "SystemPolicyRemovableVolumes"
                "SystemPolicyNetworkVolumes"
              ]
              (_: [
                {
                  IdentifierType = "path";
                  Identifier = launcher;
                  CodeRequirement = "@REQUIREMENT@";
                  Authorization = "Allow";
                }
              ]);
        }
      ];
    }
  );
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
        ${package}/bin/install-agent ${lib.getExe package} ${launcher} ${identifier} ${commands} ${profile}
    )
  '';

  # Home Manager runs in postActivation at normal priority. Its launchd
  # module can warn and continue on bootstrap errors, so check launchd
  # itself before retiring the previous commands from the root-owned file.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    if ! cmp -s ${commands} ${directory}/commands.json; then
      (
        cd ${directory}
        domain="gui/$(id -u ${lib.escapeShellArg local.user})"
        for label in ${lib.escapeShellArgs (lib.mapAttrsToList (_: agent: agent.config.Label) jobs)}; do
          plist="${
            config.home-manager.users.${local.user}.home.activationPackage
          }/LaunchAgents/$label.plist"
          expected=$(/usr/bin/plutil -extract ProgramArguments.2 raw "$plist")
          if ! /bin/launchctl print "$domain/$label" | ${pkgs.gnugrep}/bin/grep -F -- "$expected" >/dev/null; then
            echo "error: $label has not loaded its declared command; keeping previous commands" >&2
            exit 1
          fi
        done
        ${pkgs.coreutils}/bin/install -m 0644 ${commands} signing/commands.new
        mv -f signing/commands.new commands.json
      )
    fi
  '';
}
