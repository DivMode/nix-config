{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (lib) escapeShellArg getExe getExe';

  # Self-hosted GitHub Actions runners for one private repository, declared in
  # local.nix (githubRunners).
  cfg = local.githubRunners or null;

  releaseWakeShadow = cfg != null && (cfg.releaseWakeShadow or false);
  releaseWakeDir = "/private/var/db/release-wake";
  releaseWakeMarker = "${releaseWakeDir}/signal";
  releaseWakeIdentity = "0:${toString config.users.groups.${user}.gid}:660:1";

  # Keep all eight daemon definitions when reducing the declared slot count
  # on this Mac. Eight was the high-water mark (2026-11-20).
  capacity = lib.max cfg.count 8;
  root = "/var/lib/github-runners";
  # Outside `root`, which the runner account owns: a job could replace an
  # entry there with a symlink that root's activation would then follow.
  slotsDir = "/var/lib/github-runner-slots";
  logRoot = "/var/log/github-runners";
  # Physical: the JIT work folder must contain no symlink (`/var` is one);
  # see `work_folder` in ci-runner-supervisor/src/mac.rs.
  workRoot = "/private${root}/_work";
  slots = lib.genAttrs (map toString (lib.range 1 capacity)) (
    index:
    let
      name = "mac-${index}";
    in
    {
      inherit name;
      dir = "${slotsDir}/${index}";
      runnerRoot = "${root}/${name}";
      workDir = "${workRoot}/${name}";
      logDir = "${logRoot}/${name}";
    }
  );

  # Every runner shares this service account. Jobs cannot read the owner's
  # home directory, where the agent clients' state, the Connect environment
  # and the Git signer live. Nor can jobs reach the external data volume
  # despite its noowners mount: macOS privacy protection refuses a background
  # daemon there (measured 2026-10-31, a work directory there failed with
  # `find: ...: Operation not permitted`). Keep each existing work directory
  # on the system volume.
  user = "_github-runner";

  # The same listener and node runtime as the pinned nix-darwin service.
  runner = pkgs.github-runner.override { nodeRuntimes = [ "node24" ]; };
  supervisor = pkgs.callPackage ../home/ci-runner-supervisor/package.nix { };
  agentName = "ci-runner-supervisor-mac";
  systemPath = [
    "/usr/bin"
    "/bin"
    "/usr/sbin"
    "/sbin"
  ];
  checkArgs = [
    "--gh"
    (getExe pkgs.gh)
    "--repository"
    cfg.repository
    "--name"
    "mac"
    "--runners"
    (toString cfg.count)
  ];
  labels = [
    "self-hosted"
    "macOS"
    "ARM64"
  ];
  check =
    pkgs.runCommand "nix-config-github-runners-check"
      {
        nativeBuildInputs = [ pkgs.makeBinaryWrapper ];
      }
      ''
        makeWrapper ${getExe supervisor} "$out/bin/nix-config-github-runners-check" \
          ${lib.concatMapStringsSep " " (arg: "--add-flag ${escapeShellArg arg}") (
            [ "check" ] ++ checkArgs
          )}
      '';

  # The pinned module's minimal PATH for actions/checkout, plus the
  # macOS tools jobs already use (curl, unzip, security, xcrun).
  slotPath =
    let
      packages = [
        shell.bashInteractive
      ]
      ++ (with pkgs; [
        coreutils
        git
        gnutar
        gzip
      ])
      ++ [ config.nix.package ];
    in
    lib.concatStringsSep ":" ([ (lib.makeBinPath packages) ] ++ systemPath);
  slotLauncherName = "nix-config-github-runner-slot";
  slotLauncherPath = "/run/current-system/sw/bin/${slotLauncherName}";
  slotLauncher =
    pkgs.runCommand slotLauncherName
      {
        nativeBuildInputs = [ pkgs.makeBinaryWrapper ];
      }
      ''
        makeWrapper ${getExe supervisor} "$out/bin/${slotLauncherName}" \
          --add-flag slot \
          --append-flag ${escapeShellArg (getExe' runner "Runner.Listener")} \
          --set PATH ${escapeShellArg slotPath} \
          --set RUNNER_SLOT_STABLE_LAUNCHER ${escapeShellArg slotLauncherPath} \
          --set RUNNER_SLOT_STORE_LAUNCHER "$out/bin/${slotLauncherName}"
      '';
in
lib.mkIf (cfg != null) {
  assertions = [
    {
      assertion = !releaseWakeShadow || cfg.repository == "example-owner/release-repository";
      message = "githubRunners.releaseWakeShadow is only for example-owner/release-repository.";
    }
  ];

  # Keep the same nix-darwin-managed account after removing services.github-runners.
  # The owner reads the mode 0750 state and logs and publishes JIT config
  # through the group-writable slot directories.
  users = {
    users.${user} = {
      createHome = false;
      description = "GitHub Runner service user";
      gid = config.users.groups.${user}.gid;
      home = root;
      shell = "/bin/bash";
      uid = lib.mkDefault 533;
    };
    groups.${user} = {
      gid = lib.mkDefault 533;
      description = "GitHub Runner service user group";
      members = [ local.user ];
    };
    knownUsers = [ user ];
    knownGroups = [ user ];
  };

  # Jobs run below the owner's apps. Agent work ran under cpu-lock's utility
  # QoS clamp (scheduler priority 20) until 2026-11-12, when membrake dropped
  # the clamp and nice. Agent work under membrake now reads nice 0, priority
  # 31 (ps -o nice=,pri=), level with the runners. The owner's apps run at
  # 37-47 (ps -o pri, 2026-11-05: Chrome 46-47). The runners used the same
  # utility clamp until 2026-11-05, when ps showed all 140 runner processes
  # and all 356 agent processes at priority 20 under load 70-80 on 30 cores,
  # and PR gates timed out in their database job while ten sessions
  # type-checked. Three settings held them there, measured separately:
  # - taskpolicy -c utility (utility QoS): replaced by taskpolicy -d utility,
  #   which lowers only their disk I/O (setiopolicy_np, inherited by every
  #   child; a child of it read priority 31).
  # - Nice = 10: removed. Runners then read nice 0 but still priority 20.
  # - ProcessType = Standard: launchctl print showed spawn type daemon (3)
  #   at priority 20 and membrake's Interactive daemon as spawn type
  #   interactive (4) at priority 31. So runners keep Interactive.
  # Membrake (./membrake.nix) now guards memory. Four concurrent database
  # gates in the Interactive class lagged the desktop at load 62 on 30
  # cores on 2026-11-03, before the disk and memory limits.
  launchd.daemons = lib.mapAttrs' (
    _: slot:
    lib.nameValuePair "github-runner-${slot.name}" {
      environment = {
        HOME = slot.runnerRoot;
        RUNNER_ROOT = slot.runnerRoot;
      };
      serviceConfig = {
        # Keep the plist identical across runner closure changes so
        # nix-darwin leaves in-flight jobs alone.
        # wait4path rechecks on mount events. nix-darwin's activation-scripts.nix
        # loads daemons before updating /run/current-system, so wait for the Nix
        # volume and let KeepAlive retry if the launcher is still absent.
        ProgramArguments = [
          "/bin/sh"
          "-c"
          ''/bin/wait4path /nix/var/nix && exec /usr/sbin/taskpolicy -d utility ${slotLauncherPath} "$0"''
          slot.dir
        ];
        UserName = user;
        WorkingDirectory = slot.runnerRoot;
        KeepAlive = true;
        ProcessType = "Interactive";
        RunAtLoad = true;
        # The slot exits after every job, so launchd's throttle paces normal
        # turnover: keep it short. A failed listener already waits
        # FAILURE_BACKOFF (60 s) in the slot before it exits.
        ThrottleInterval = 5;
        StandardErrorPath = "${slot.logDir}/launchd-stderr.log";
        StandardOutPath = "${slot.logDir}/launchd-stdout.log";
      };
    }
  ) slots;

  home-manager.users.${local.user} =
    { config, ... }:
    let
      log = "${config.home.homeDirectory}/Library/Logs/${agentName}.log";
    in
    {
      launchd.agents.${agentName} = {
        enable = true;
        config = {
          ProgramArguments = [
            (getExe supervisor)
            "run"
            "--slots-dir"
            slotsDir
            "--capacity"
            (toString capacity)
            "--work-root"
            workRoot
            "--slot-launcher"
            slotLauncherPath
            "--log"
            log
          ]
          ++ checkArgs
          ++ lib.concatMap (label: [
            "--label"
            label
          ]) labels;
          RunAtLoad = true;
          KeepAlive = true;
          ThrottleInterval = 60;
          ProcessType = "Background";
          EnvironmentVariables = {
            PATH = lib.concatStringsSep ":" systemPath;
            HOME = config.home.homeDirectory;
          };
          # The supervisor reopens this path on each line for newsyslog.
          StandardOutPath = log;
          StandardErrorPath = log;
        };
      };

      launchd.agents.release-wake-shadow = lib.mkIf releaseWakeShadow {
        enable = true;
        config = {
          ProgramArguments = [
            "/bin/sh"
            "-c"
            ''
              [ ! -L "$1" ] && [ -f "$1" ] || exit 1
              metadata=$(/usr/bin/stat -f '%u:%g:%Lp:%l:%m' "$1") || exit 1
              case "$metadata" in
                "$2":*) printf '%s release-wake-shadow: observed marker_unix=%s\n' \
                  "$(/bin/date -u +%FT%TZ)" "''${metadata##*:}" ;;
                *) exit 1 ;;
              esac
            ''
            "release-wake-shadow"
            releaseWakeMarker
            releaseWakeIdentity
          ];
          WatchPaths = [ releaseWakeMarker ];
          ThrottleInterval = 20;
          StandardOutPath = "${config.home.homeDirectory}/Library/Logs/release-wake-shadow.log";
          StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/release-wake-shadow.log";
        };
      };
    };

  environment.systemPackages = [
    check
    slotLauncher
  ];

  # After account creation and before launchd loads the slot daemons. Root
  # sets ownership only on paths whose parent root owns. Everything under
  # `root` belongs to the runner account, whose jobs could plant a symlink
  # there, so it is created as that account and gains nothing by one.
  system.activationScripts.launchd.text =
    let
      install = getExe' pkgs.coreutils "install";
    in
    lib.mkBefore ''
      ${install} -d -m 0755 -o ${user} -g ${user} ${root}
      ${install} -d -m 0755 -o root -g wheel ${slotsDir} ${logRoot}
      ${lib.concatMapStrings (slot: ''
        /usr/bin/sudo -u ${user} /bin/mkdir -p -m 0750 ${escapeShellArg slot.runnerRoot} ${escapeShellArg slot.workDir}
        ${install} -d -m 0750 -o ${user} -g ${user} ${escapeShellArg slot.logDir}
        ${install} -d -m 0770 -o ${escapeShellArg local.user} -g ${user} ${escapeShellArg slot.dir}
      '') (lib.attrValues slots)}
      ${getExe' pkgs.coreutils "rm"} -f ${root}/registration-token
      ${lib.optionalString releaseWakeShadow ''
        wakeFail() { printf 'Release wake marker: %s\n' "$1" >&2; exit 1; }
        [ ! -L ${releaseWakeDir} ] || wakeFail 'refusing a linked directory'
        if [ ! -e ${releaseWakeDir} ]; then
          ${install} -d -m 0755 -o root -g wheel ${releaseWakeDir}
        fi
        [ -d ${releaseWakeDir} ] &&
          [ "$(/usr/bin/stat -f '%u:%Lp' ${releaseWakeDir})" = "0:755" ] || wakeFail 'directory is not root:0755'
        [ ! -L ${releaseWakeMarker} ] || wakeFail 'refusing a linked marker'
        if [ ! -e ${releaseWakeMarker} ]; then
          ${install} -m 0660 -o root -g ${user} /dev/null ${releaseWakeMarker}
        fi
        [ -f ${releaseWakeMarker} ] &&
          [ "$(/usr/bin/stat -f '%u:%g:%Lp:%l' ${releaseWakeMarker})" = "${releaseWakeIdentity}" ] || wakeFail 'marker ownership, mode or link count is unexpected'
      ''}
    '';
}
