# The names System Settings > General > Login Items & Extensions shows for the
# launchd jobs here. macOS names an unsigned job after the first program in its
# plist, so all of them were "sh" (`sfltool dumpbtm`, macOS 27.0.1, 2026-12-22:
# "Name: sh", "Executable Path: /bin/sh"). Each job now starts a script that has
# the job's name and becomes the command the job had before: one process, with
# the same arguments, environment and signals, and the same wait for the Nix
# store. A script is enough: `dumpbtm` lists Home Manager's `#!/bin/sh`
# launchers by their file name
# (https://github.com/nix-community/home-manager/pull/9657). Those are in the
# store, where launchd can't start them at boot (../../lib/launchd.nix), so
# these are copies on the Data volume.
{
  config,
  host,
  lib,
  local,
  pkgs,
  ...
}:
let
  # A new command restarts its job, and this changes all of them. On the Studio
  # that would interrupt CI runners, Herdr and releases, so it stays off there
  # until that Mac moves into Apple Business.
  nameJobs = host == "travel-mac";

  # For a job whose own name doesn't read well: "prune-caches" becomes "Prune
  # caches" by itself.
  names = {
    activate-system = "Nix setup at startup";
    agy-update = "Antigravity update";
    baredeck-unifi-key = "BareDeck UniFi key";
    chatgpt-allow-apps = "ChatGPT allowed apps";
    cli-proxy-api = "CLIProxyAPI";
    cpa-manager-plus = "CPA Manager Plus";
    disable-external-spotlight = "Spotlight off for external drives";
    fseventsd-guard = "File events memory guard";
    fseventsd-guard-evidence = "File events memory reports";
    home-vpn = "Home VPN";
    home-vpn-key = "Home VPN key";
    kache = "Kache build cache";
    nix-gc = "Nix garbage collection";
  };
  nameOf = job: names.${job} or (lib.toSentenceCase (lib.replaceStrings [ "-" ] [ " " ] job));

  inherit (import ../../lib/launchd.nix) launchers;
  shell = import ../../lib/shell.nix { inherit pkgs; };

  # nix-darwin's own jobs and the ones declared here.
  named = lib.mkOption {
    apply =
      if !nameJobs then
        lib.id
      else
        lib.mapAttrs (
          job: definition:
          let
            inherit (definition.serviceConfig) Program ProgramArguments;
            arguments = if ProgramArguments == null then [ ] else ProgramArguments;
          in
          definition
          // {
            serviceConfig = definition.serviceConfig // {
              Program = null;
              ProgramArguments = [
                "${launchers}/${nameOf job}"
              ]
              # launchd runs Program, when set, in place of the first argument.
              ++ (if Program == null then arguments else [ Program ] ++ lib.drop 1 arguments);
            };
          }
        );
  };

  homeAgents = lib.filterAttrs (
    _: agent: agent.enable
  ) config.home-manager.users.${local.user}.launchd.agents;

  # The line that tells these files from anyone else's.
  marker = "# Installed by nix-config, modules/darwin/job-names.nix.";
  launcher = pkgs.writeText "job-launcher" ''
    #!/bin/sh
    ${marker}
    exec "$@"
  '';
  wanted = pkgs.linkFarm "job-launchers" (
    lib.genAttrs (map nameOf (
      lib.concatMap lib.attrNames [
        config.launchd.daemons
        config.launchd.agents
        config.launchd.user.agents
        homeAgents
      ]
    )) (_: launcher)
  );

  # Root starts some of these, so only root can write them or their directory.
  sync = shell.writeShellScript "sync-job-launchers" ''
    set -euo pipefail
    PATH=${
      lib.makeBinPath [
        pkgs.coreutils
        pkgs.gnugrep
      ]
    }
    directory=${launchers}
    ours() { [[ -f $1 && ! -L $1 ]] && grep -qxF ${lib.escapeShellArg marker} "$1"; }
    case $1 in
      install)
        for launcher in ${wanted}/*; do
          target=$directory/''${launcher##*/}
          if [[ -e $target || -L $target ]] && ! ours "$target"; then
            echo "Refusing to replace $target: this configuration did not install it." >&2
            exit 1
          fi
        done
        install -d -o root -g wheel -m 0755 "$directory"
        for launcher in ${wanted}/*; do
          target=$directory/''${launcher##*/}
          if /usr/bin/cmp -s "$launcher" "$target"; then continue; fi
          # Renamed into place: a file cut short by a power loss would have no
          # marker, and every later activation would refuse to replace it.
          install -o root -g wheel -m 0555 "$launcher" "$directory/.new"
          mv -f "$directory/.new" "$target"
        done
        ;;
      clean)
        for target in "$directory"/*; do
          if [[ ! -e ${wanted}/''${target##*/} ]] && ours "$target"; then rm "$target"; fi
        done
        ;;
    esac
  '';
in
{
  options.launchd = {
    daemons = named;
    agents = named;
    user.agents = named;
  };

  config = lib.mkIf nameJobs {
    # Home Manager puts /bin/sh in front of every agent as it renders the plists
    # (mutateConfig in its modules/launchd/default.nix), so the name goes in
    # front of that, in the rendered files. A plist of another shape fails the
    # build.
    home-manager.users.${local.user}.home.extraBuilderCommands = lib.mkAfter ''
      agents=$(readlink "$out/LaunchAgents")
      rm "$out/LaunchAgents"
      mkdir "$out/LaunchAgents"
      ${lib.concatStrings (
        lib.mapAttrsToList (job: agent: ''
          substitute "$agents/${agent.config.Label}.plist" "$out/LaunchAgents/${agent.config.Label}.plist" \
            --replace-fail ${lib.escapeShellArg "<key>ProgramArguments</key>\n\t<array>"} ${lib.escapeShellArg "<key>ProgramArguments</key>\n\t<array>\n\t\t<string>${lib.escapeXML "${launchers}/${nameOf job}"}</string>"}
        '') homeAgents
      )}
    '';

    # Before nix-darwin, and later Home Manager, loads the jobs.
    system.activationScripts.launchd.text = lib.mkBefore ''
      ${sync} install
    '';
    # After both, when no loaded job starts an old name any more.
    system.activationScripts.postActivation.text = lib.mkAfter ''
      ${sync} clean
    '';
  };
}
