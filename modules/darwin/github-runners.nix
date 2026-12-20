{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (import ../../lib/launchd.nix) waitForStore;
  inherit (lib) escapeShellArg getExe getExe';

  # Self-hosted GitHub Actions runners for one private repository, declared in
  # local.nix (githubRunners).
  cfg = local.githubRunners or null;

  # Keep all eight daemon definitions when reducing the declared slot count
  # on this Mac. Eight was the high-water mark (2026-11-20).
  capacity = lib.max cfg.count 8;
  accountHome = "/var/lib/github-runners";
  # The old supervisor can still publish the previous work folder while
  # activation reloads the daemons. Never consume its pending JIT files.
  slotsDir = "/var/lib/github-runner-work-slots";
  logRoot = "/var/log/github-runners";
  volume = "/Volumes/Data";
  # An APFS volume in Data's container, not a disk image. A sparse image on
  # Data is served by one diskimages-helper thread that answers each request
  # with a synchronous pread or pwrite before taking the next (sample(1),
  # 2026-12-20). During a gate that day, job reads on the image averaged
  # 8.4 ms (fs_usage, 13,898 reads in 20 s); reads on Data, on the same
  # disk, averaged 0.14 ms. The kernel refuses to attach an image whose file
  # is on Data (`hdiutil attach -kernel`: Cannot allocate memory), although
  # the same image attaches on the internal disk. The volume has no reserve,
  # so the quota bounds it.
  volumeName = "RunnerWork";
  quota = "256g";
  # The mount must be a sibling of Data. The listener's
  # IOUtil.ValidateExecutePermission lists every ancestor. With a nested
  # mount it failed on /Volumes/Data/github-runners (2026-12-20).
  root = "/Volumes/${volumeName}";
  # Physical: the JIT work folder must contain no symlink (`/var` is one);
  # see `work_folder` in ci-runner-supervisor/src/mac.rs.
  workRoot = "${root}/_work";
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
  # and the Git signer live. macOS refused the daemon's direct access to
  # Data (2026-10-31, `find: ...: Operation not permitted`). Keep that
  # protection on the noowners volume. Only root mounts the job volume, with
  # ownership and without browsing. The sparse image volume carried the
  # same statfs REMOVABLE flag as Data and was never refused; Data differs
  # in being noowners and browsable.
  user = "_github-runner";
  uid = toString config.users.users.${user}.uid;
  gid = toString config.users.groups.${user}.gid;

  requireData = ''
    set -euo pipefail
    refuse() { echo "GitHub runner storage: $*" >&2; exit 1; }
    mounts=$(/sbin/mount)
    [[ $mounts =~ (^|$'\n')/dev/(disk[0-9s]+)" on ${volume} (apfs," ]] || refuse "${volume} is not mounted"
    # Look up the APFS volume under its physical device without opening
    # a Disk Management authorization session from each listener.
    # Keep the native XML: attached images add binary data to this plist.
    disk=''${BASH_REMATCH[2]}
    container=''${disk%s*}
    external=$(/usr/sbin/ioreg -arl -c IOBlockStorageDevice |
      /usr/bin/xmllint --xpath "boolean(/plist/array/dict[
        dict/key[.='Physical Interconnect Location']/following-sibling::*[1]='External'
      ]//key[.='BSD Name']/following-sibling::*[1]='$disk')" -)
    [[ $external == true ]] || refuse "${volume} must be external"
  '';

  # The volume at the job mount must be the one named RunnerWork in Data's
  # container, mounted with ownership. The I/O Registry names it without
  # opening a Disk Management session from each listener.
  checkStorage = shell.writeShellScript "check-github-runner-storage" ''
    ${requireData}
    device=$(printf '%s\n' "$mounts" | /usr/bin/awk '
      $2 == "on" && $3 == "${root}" && $4 == "(apfs," {print $1}')
    [[ $device =~ ^/dev/($container"s"[0-9]+)$ && $device != /dev/$disk ]] ||
      refuse "${root} must be an APFS volume in the container of ${volume}"
    id=''${BASH_REMATCH[1]}
    named=$(/usr/sbin/ioreg -ar -c AppleAPFSVolume -d 1 |
      /usr/bin/xmllint --xpath "boolean(/plist/array/dict[
        key[.='BSD Name']/following-sibling::*[1]='$id' and
        key[.='IORegistryEntryName']/following-sibling::*[1]='${volumeName}'])" -)
    [[ $named == true ]] || refuse "the volume at ${root} is not named ${volumeName}"
    flags=$(printf '%s\n' "$mounts" | /usr/bin/awk -v dev="$device" '
      $1 == dev && $2 == "on" && $3 == "${root}" && $4 == "(apfs," {print}')
    [[ $flags == *nodev* && $flags == *nosuid* && $flags == *nobrowse* && $flags != *noowners* ]] ||
      refuse "expected APFS with owners,nosuid,nodev,nobrowse at ${root}"
  '';

  # Root only. A user mount with owners made Disk Arbitration request
  # interactive authorization (storagekitd, 2026-12-20). Use the system
  # mount helper directly, outside any login.
  mountStorage = shell.writeShellScript "mount-github-runner-storage" ''
    ${requireData}
    [[ $EUID == 0 ]] || refuse "only root may mount runner storage"
    [[ ! -L ${root} ]] || refuse "symlink at ${root}"
    lookup() {
      /usr/sbin/diskutil apfs list -plist "$container" | /usr/bin/plutil -convert json -o - - |
        ${getExe pkgs.jq} -er '[.Containers[0].Volumes[] | select(.Name == "${volumeName}") | .DeviceIdentifier] |
          if length > 1 then error("more than one ${volumeName} volume") else .[0] // "" end'
    }
    id=$(lookup) || refuse "expected at most one ${volumeName} volume in $container"
    if [[ -z $id && $1 == provision ]]; then
      /usr/sbin/diskutil apfs addVolume "$container" APFS ${volumeName} -quota ${quota} -nomount
      id=$(lookup) || refuse "expected at most one ${volumeName} volume in $container"
    fi
    [[ $id =~ ^$container"s"[0-9]+$ && $id != "$disk" ]] || refuse "no ${volumeName} volume in $container"
    # Disk Arbitration mounts the volume itself when the disk appears,
    # browsable and without ownership. Replace any such mount.
    if [[ $mounts == *$'\n'"/dev/$id on "* || $mounts == "/dev/$id on "* ]] && ! ${checkStorage}; then
      /sbin/umount "/dev/$id"
      mounts=$(/sbin/mount)
    fi
    if [[ "$mounts" != *" on ${root} ("* ]]; then
      if [[ -e ${root} ]]; then
        [[ -d ${root} && -r ${root} && -x ${root} ]] || refuse "${root} is inaccessible"
        shopt -s dotglob nullglob
        entries=(${root}/*)
        (( ''${#entries[@]} == 0 )) || refuse "${root} is occupied"
      else
        /bin/mkdir ${root}
      fi
      /sbin/mount -t apfs -o owners,nosuid,nodev,nobrowse,nofollow "/dev/$id" ${root}
    fi
    cd -P ${root}
    ${checkStorage}
    [[ $PWD == ${root} && . -ef ${root} ]] || refuse "lost mount at ${root}"
    # Only change the pinned filesystem root, never a path inside a runner
    # directory.
    if [[ $1 == provision && $(/usr/bin/stat -f %u:%g:%Lp .) != ${uid}:${gid}:750 ]]; then
      /usr/sbin/chown ${uid}:${gid} .
      /bin/chmod 0750 .
    fi
  '';

  # Only the service account creates directories on the job volume. Check
  # each component before descending, including on subsequent launches.
  slotStorage = shell.writeShellScript "github-runner-directories" ''
    set -eu
    ${checkStorage}
    cd -P ${root}
    [[ $PWD == ${root} ]] || { echo "Expected physical mount at ${root}" >&2; exit 1; }
    for name in "$@"; do
      for dir in _work "$name" "_work/$name" "_work/$name/_tool" "_work/$name/_temp"; do
        if [[ ! -e $dir ]]; then
          /bin/mkdir -m 0750 "$dir"
        fi
        if [[ -L $dir || ! -d $dir || ! -O $dir || ! -G $dir || ! -w $dir ]]; then
          echo "Unsafe runner directory: $PWD/$dir" >&2
          exit 1
        fi
      done
    done
  '';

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
  # Extra labels for some slots (slot number -> labels), so a workflow can
  # route a job kind to exactly those slots: GitHub holds the job in its own
  # queue until one of them is free, without occupying any other slot. The
  # supervisor replaces an idle registration whose labels differ, so a change
  # here takes effect on activation.
  slotLabels = lib.concatLists (
    lib.mapAttrsToList (slot: map (label: "${slot}=${label}")) (cfg.slotLabels or { })
  );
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
  # The old generation has no launcher by this name. A newly loaded
  # daemon must wait for the first switch before it can take a job.
  slotLauncherName = "nix-config-github-runner-work-slot";
  slotLauncherPath = "/run/current-system/sw/bin/${slotLauncherName}";
  # A slot can wait for a JIT config across a disconnection. Recheck at
  # the actual listener boundary, including the slot's inherited cwd.
  startListener = shell.writeShellScript "start-github-runner-listener" ''
    set -eu
    ${checkStorage}
    [[ . -ef $RUNNER_ROOT ]] || { echo "Lost runner directory: $RUNNER_ROOT" >&2; exit 1; }
    exec ${getExe' runner "Runner.Listener"} "$@"
  '';
  startSlot = shell.writeShellScript "start-github-runner-slot" ''
    set -eu
    ${slotStorage} "''${RUNNER_ROOT##*/}"
    exec ${getExe supervisor} slot "$1" ${startListener}
  '';
  startSupervisor = shell.writeShellScript "start-github-runner-supervisor" ''
    set -e
    ${checkStorage}
    exec ${getExe supervisor} "$@"
  '';
  slotLauncher =
    pkgs.runCommand slotLauncherName
      {
        nativeBuildInputs = [ pkgs.makeBinaryWrapper ];
      }
      ''
        makeWrapper ${startSlot} "$out/bin/${slotLauncherName}" \
          --set PATH ${escapeShellArg slotPath} \
          --set RUNNER_SLOT_STABLE_LAUNCHER ${escapeShellArg slotLauncherPath} \
          --set RUNNER_SLOT_STORE_LAUNCHER "$out/bin/${slotLauncherName}"
      '';
in
lib.mkIf (cfg != null) {
  # The supervisor refuses these too, but only after activation, and then
  # stops refilling slots; fail the build instead.
  assertions = [
    {
      assertion = builtins.all (slot: builtins.elem slot (map toString (lib.range 1 cfg.count))) (
        builtins.attrNames (cfg.slotLabels or { })
      );
      message = "githubRunners.slotLabels keys must be slot numbers from 1 to githubRunners.count.";
    }
    {
      # GitHub compares labels without regard to case.
      assertion = builtins.all (
        extra:
        let
          names = map lib.toLower (labels ++ extra);
        in
        builtins.all (label: label != "" && lib.trim label == label) extra
        && builtins.length (lib.unique names) == builtins.length names
      ) (builtins.attrValues (cfg.slotLabels or { }));
      message = "githubRunners.slotLabels labels must be non-empty, without surrounding spaces, and differ (ignoring case) from each other and from self-hosted, macOS and ARM64.";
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
      home = accountHome;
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
  launchd.daemons =
    lib.mapAttrs' (
      _: slot:
      lib.nameValuePair "github-runner-${slot.name}" {
        environment = rec {
          HOME = slot.runnerRoot;
          RUNNER_ROOT = slot.runnerRoot;
          # No TMPDIR: jobs keep the internal /private/tmp. Test PostgreSQL
          # data under TMPDIR on the image took 3.6-4.2 s to set up instead of
          # 1.5-2.3 s, and every database lane timed out (2026-12-20).
          RUNNER_TEMP = "${slot.workDir}/_temp";
          RUNNER_TOOL_CACHE = "${slot.workDir}/_tool";
          AGENT_TOOLSDIRECTORY = RUNNER_TOOL_CACHE;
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
    ) slots
    // {
      # No resident process. The job also runs when Data arrives after boot.
      github-runner-storage.serviceConfig = {
        ProgramArguments = waitForStore [
          "${mountStorage}"
          "attach"
        ];
        RunAtLoad = true;
        StartOnMount = true;
        StandardErrorPath = "${logRoot}/storage.log";
      };
    };

  home-manager.users.${local.user} =
    { config, ... }:
    let
      log = "${config.home.homeDirectory}/Library/Logs/${agentName}.log";
    in
    {
      # An agent, not a daemon: it needs the owner's gh login from the login
      # keychain, and a daemon would start no sooner after a restart
      # (../home/ci-runner-vm.nix, beside its runnerConfig).
      launchd.agents.${agentName} = {
        enable = true;
        config = {
          ProgramArguments = [
            "${startSupervisor}"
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
          ]) labels
          ++ lib.concatMap (value: [
            "--slot-label"
            value
          ]) slotLabels;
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
    };

  environment.systemPackages = [
    check
    slotLauncher
  ];

  # After account creation and before launchd loads the slot daemons.
  # Root sets ownership only on paths whose parent root owns.
  system.activationScripts.launchd.text =
    let
      install = getExe' pkgs.coreutils "install";
    in
    lib.mkBefore ''
      ${mountStorage} provision
      /usr/bin/sudo -H -u ${user} ${slotStorage} ${
        lib.concatMapStringsSep " " (slot: slot.name) (lib.attrValues slots)
      }
      ${install} -d -m 0755 -o ${user} -g ${user} ${accountHome}
      ${install} -d -m 0755 -o root -g wheel ${slotsDir} ${logRoot}
      ${lib.concatMapStrings (slot: ''
        ${install} -d -m 0750 -o ${user} -g ${user} ${escapeShellArg slot.logDir}
        ${install} -d -m 0770 -o ${escapeShellArg local.user} -g ${user} ${escapeShellArg slot.dir}
      '') (lib.attrValues slots)}
    '';
}
