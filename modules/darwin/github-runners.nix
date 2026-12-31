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

  # Keep all eight daemon definitions when reducing the declared slot count
  # on this Mac. Eight was the high-water mark (2026-11-20).
  capacity = lib.max cfg.count 8;
  accountHome = "/var/lib/github-runners";
  # The old supervisor can still publish the previous work folder while
  # activation reloads the daemons. Never consume its pending JIT files.
  slotsDir = "/var/lib/github-runner-image-slots";
  logRoot = "/var/log/github-runners";
  volume = "/Volumes/Data";
  storage = "${volume}/github-runners";
  # Each slot is its own image on Data, mounted in a directory only root can
  # write. The mounts must not sit under Data: the listener's
  # IOUtil.ValidateExecutePermission lists every ancestor, and failed on
  # /Volumes/Data/github-runners (2026-12-20).
  # One diskimages-helper thread serves all I/O of an image, a synchronous
  # pread or pwrite per request (sample(1), 2026-12-20). With every slot on
  # one image, job reads averaged 8.4 ms during a gate (fs_usage, 13,898
  # reads in 20 s); reads on Data itself, on the same disk, averaged 0.14 ms.
  # The image device then queued up to nine requests and took 18 ms per read;
  # with an empty queue it took 0.2 to 0.5 ms. HOME shares the slot's image
  # with its work folder: Bun clones its cache into node_modules only within
  # one volume. With the cache on another image, a cold install took 116 s.
  # Both ways around the helper failed. The kernel will not attach
  # an image stored on the external disk (`hdiutil attach -kernel`: Cannot
  # allocate memory), and macOS privacy protection refused the slot on a
  # plain APFS volume there (tccd: Refusing TCCAccessRequest for
  # kTCCServiceSystemPolicyRemovableVolumes, 2026-12-20).
  # Physical: the JIT work folder must contain no symlink (`/var` is one);
  # see `work_folder` in ci-runner-supervisor/src/mac.rs.
  workRoot = "/Volumes/RunnerSlots";
  # Test databases and simulated Durable Objects live only as long as their job.
  # On the internal disk one API lane wrote 8.6 GB, and during gates the lanes
  # stood still together for 1 to 5 s, at the moments when small writes to that
  # disk took up to 1.6 s. Tests failed at their time limits. In memory the same
  # lane wrote nothing, held 1.9 GB at most and took 80 s instead of 100 s
  # (2026-12-25). A tmpfs only takes memory for the files it holds. The size is
  # the limit for all slots together.
  memoryRoot = "${workRoot}/memory";
  memorySize = "24g";
  slots = lib.genAttrs (map toString (lib.range 1 capacity)) (
    index:
    let
      name = "mac-${index}";
    in
    {
      inherit name;
      dir = "${slotsDir}/${index}";
      # HOME, RUNNER_ROOT and the JIT work folder.
      root = "${workRoot}/${name}";
      logDir = "${logRoot}/${name}";
    }
  );
  slotNames = lib.concatMapStringsSep " " (slot: slot.name) (lib.attrValues slots);
  # The supervisor starts only the declared slots, so only they must be ready.
  activeSlotNames = lib.concatMapStringsSep " " (index: "mac-${toString index}") (
    lib.range 1 cfg.count
  );

  # Every runner shares this service account. Jobs cannot read the owner's
  # home directory, where the agent clients' state, the Connect environment
  # and the Git signer live. macOS refused the daemon's direct access to
  # Data (2026-10-31, `find: ...: Operation not permitted`). Keep that
  # protection on the noowners volume. Only root mounts the job volume.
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
    external=$(/usr/sbin/ioreg -arl -c IOBlockStorageDevice |
      /usr/bin/xmllint --xpath "boolean(/plist/array/dict[
        dict/key[.='Physical Interconnect Location']/following-sibling::*[1]='External'
      ]//key[.='BSD Name']/following-sibling::*[1]='$disk')" -)
    [[ $external == true ]] || refuse "${volume} must be external"
  '';

  # Match a mounted APFS device to the exact image, even on a restart.
  # The daemon can check this without opening the backing file on Data.
  # Arguments: image, mount point.
  checkImage = shell.writeShellScript "check-github-runner-image" ''
    ${requireData}
    device=$(/usr/bin/hdiutil info -plist | /usr/bin/plutil -convert json -o - - |
      ${getExe pkgs.jq} -er --arg image "$1" --arg point "$2" '.images[] | select(."image-path" == $image) |
        ."system-entities"[] | select(."mount-point" == $point) | ."dev-entry"') ||
      refuse "$1 is not mounted at $2"
    flags=$(printf '%s\n' "$mounts" | /usr/bin/awk -v dev="$device" -v point="$2" '
      $1 == dev && $2 == "on" && $3 == point && $4 == "(apfs," {print}')
    [[ $flags == *nodev* && $flags == *nosuid* && $flags != *noowners* ]] ||
      refuse "expected APFS with owners,nosuid,nodev at $2"
  '';
  # Argument: slot name.
  checkSlot = shell.writeShellScript "check-github-runner-slot-storage" ''
    [[ $1 =~ ^mac-[0-9]+$ ]] || { echo "GitHub runner storage: bad slot name $1" >&2; exit 1; }
    exec ${checkImage} "${storage}/work-$1.sparseimage" "${workRoot}/$1"
  '';
  checkStorage = shell.writeShellScript "check-github-runner-storage" ''
    set -e
    for name in ${activeSlotNames}; do
      ${checkSlot} "$name"
    done
  '';

  # Root only, under a lock: the storage job and the activation can run at
  # the same time, and a second mount would hide the files of the first.
  mountMemory = shell.writeShellScript "mount-github-runner-memory" ''
    set -euo pipefail
    mounts=$(/sbin/mount)
    if [[ $mounts != *" on ${memoryRoot} (tmpfs,"* ]]; then
      [[ ! -L ${memoryRoot} ]]
      /bin/mkdir -p -m 0755 ${memoryRoot}
      /sbin/mount_tmpfs -e -s ${memorySize} -o nosuid,nodev,nobrowse ${memoryRoot}
    fi
    /usr/sbin/chown ${uid}:${gid} ${memoryRoot}
    /bin/chmod 0750 ${memoryRoot}
  '';

  # Deleting a job inside APFS leaves the sparse image at its high-water
  # mark. hdiutil(1) warns that a power loss during compact can damage a
  # SPARSE image. Compact a same-volume clone and publish it only on success.
  compactImage = shell.writeShellScript "compact-github-runner-image" ''
    set -euo pipefail
    image=$1
    detached() {
      [[ -f $image && ! -L $image && $(/usr/bin/stat -f %l "$image") == 1 ]] || return 1
      /usr/bin/hdiutil info -plist | /usr/bin/plutil -convert json -o - - |
        ${getExe pkgs.jq} -e --arg image "$image" '
          (.images | type == "array") and all(.images[];
            (."image-path" | ascii_downcase) != ($image | ascii_downcase))' >/dev/null
    }
    # An image can be attached without a mount point. Also leave space for
    # a full 64 GiB copy if cloning falls back to copying, plus 16 GiB.
    detached
    free=$(/bin/df -Pk "$image" | /usr/bin/awk 'NR == 2 {print $4}')
    (( free >= 80 * 1024 * 1024 ))
    original=$(/usr/bin/stat -f '%d:%i:%z:%m:%c' "$image")
    scratch=$(/usr/bin/mktemp -d "''${image%/*}/.compact.XXXXXXXX")
    copy="$scratch/work.sparseimage"
    trap 'if [[ -f $copy ]]; then /bin/unlink "$copy"; fi; /bin/rmdir "$scratch"' EXIT
    /bin/cp -cp "$image" "$copy"
    /usr/bin/hdiutil compact -stdinpass "$copy" </dev/null >&2
    before=$(/usr/bin/stat -f %b "$image")
    after=$(/usr/bin/stat -f %b "$copy")
    if (( after > 0 && after < before )); then
      detached
      [[ $(/usr/bin/stat -f '%d:%i:%z:%m:%c' "$image") == "$original" ]]
      /bin/mv -f "$copy" "$image"
      echo "GitHub runner storage: reclaimed $(( (before - after) / 2048 )) MiB from $image" >&2
    fi
  '';

  # Serialize activation and StartOnMount before taking the mount snapshot.
  mountStorage = shell.writeShellScript "mount-github-runner-storage" ''
    exec /usr/bin/lockf -k /var/run/github-runner-storage.lock ${mountSlots} "$@"
  '';

  # What the login agent below starts: root through ./sudo.nix's rule, for a
  # script in the store, which only root can change.
  attachStorage = shell.writeShellScript "attach-github-runner-storage" ''
    exec /usr/bin/sudo -n -H ${mountStorage} attach
  '';

  # Root only. A user mount with owners made Disk Arbitration request
  # interactive authorization (storagekitd, 2026-12-20). Attach just the
  # device, then use the system mount helper directly, as root.
  mountSlots = shell.writeShellScript "mount-github-runner-slots" ''
    ${requireData}
    [[ $EUID == 0 ]] || refuse "only root may mount runner storage"
    mode=$1
    cd -P ${volume}
    [[ $PWD == ${volume} && ! -L ${storage} ]] || refuse "unsafe path to ${storage}"
    if [[ $mode == provision && ! -e ${storage} ]]; then
      /bin/mkdir ${storage}
    fi
    [[ -d ${storage} && $(/usr/bin/stat -f %d ${storage}) == "$(/usr/bin/stat -f %d .)" ]] ||
      refuse "${storage} must be a directory on ${volume}"
    # Arguments: image, mount point, volume name, size.
    mountImage() {
      local image=$1 point=$2 device entries blocks
      [[ ! -L $image && ! -L $point ]] || refuse "symlink at $image or $point"
      if [[ "$mounts" != *" on $point ("* ]]; then
        if [[ -e $point ]]; then
          [[ -d $point && -r $point && -x $point ]] || refuse "$point is inaccessible"
          shopt -s dotglob nullglob
          entries=("$point"/*)
          shopt -u dotglob nullglob
          (( ''${#entries[@]} == 0 )) || refuse "$point is occupied"
        else
          /bin/mkdir "$point"
        fi
        if [[ $mode == provision && ! -e $image ]]; then
          /usr/bin/hdiutil create -type SPARSE -size "$4" -fs APFS -volname "$3" "$image"
        fi
        [[ -f $image && -r $image && -w $image ]] || refuse "missing or inaccessible $image"
        # 48 GiB allocated (stat counts 512-byte blocks), 75% of a slot.
        # Never take a mounted slot offline to compact it.
        blocks=$(/usr/bin/stat -f %b "$image")
        if (( blocks >= 48 * 1024 * 2048 )); then
          ${compactImage} "$image" ||
            echo "GitHub runner storage: skipped compaction of $image, continuing with original" >&2
        fi
        # A GPT image has both a physical store and a synthesized disk.
        # Select the single APFS volume, never a partition by disk number.
        device=$(/usr/bin/hdiutil attach -nomount -plist -stdinpass "$image" </dev/null |
          /usr/bin/plutil -extract system-entities json -o - - |
          ${getExe pkgs.jq} -er '.[] | select(."content-hint" == "41504653-0000-11AA-AA11-00306543ECAC") | ."dev-entry"')
        [[ $device =~ ^/dev/disk[0-9]+s[0-9]+$ ]] || refuse "expected one APFS volume in $image"
        /sbin/mount -t apfs -o owners,nosuid,nodev,nobrowse,nofollow "$device" "$point"
      fi
      (
        cd -P "$point"
        ${checkImage} "$image" "$point"
        [[ $PWD == "$point" && . -ef "$point" ]] || refuse "lost mount at $point"
        # APFS did not honor hdiutil create's uid/gid options. Only change
        # the pinned filesystem root, never a path inside a runner directory.
        if [[ $mode == provision && $(/usr/bin/stat -f %u:%g:%Lp .) != ${uid}:${gid}:750 ]]; then
          /usr/sbin/chown ${uid}:${gid} .
          /bin/chmod 0750 .
        fi
      )
    }
    # Root alone writes the parent of the slot mounts.
    [[ ! -L ${workRoot} ]] || refuse "symlink at ${workRoot}"
    if [[ ! -e ${workRoot} ]]; then
      /bin/mkdir -m 0755 ${workRoot}
    fi
    [[ -d ${workRoot} && $(/usr/bin/stat -f %u:%g:%Lp ${workRoot}) == 0:0:755 ]] ||
      refuse "${workRoot} must be a root-owned directory with mode 0755"
    # Jobs run without the folder in memory too, so its failure must not keep
    # the slots from starting.
    /usr/bin/lockf -k /var/run/github-runner-memory.lock ${mountMemory} ||
      echo "GitHub runner storage: no folder in memory at ${memoryRoot}" >&2
    # One slot's failure must not leave the later slots unmounted. Bash
    # ignores errexit in a subshell tested by || or if, so test its status.
    failed=0
    for name in ${slotNames}; do
      set +e
      (
        set -e
        mountImage "${storage}/work-$name.sparseimage" "${workRoot}/$name" "work-$name" 64g
      )
      status=$?
      set -e
      (( status == 0 )) || failed=1
    done
    exit "$failed"
  '';

  # Only the service account creates directories on the job volumes. Check
  # each component before descending, including on subsequent launches.
  slotStorage = shell.writeShellScript "github-runner-directories" ''
    set -eu
    ensure() {
      if [[ ! -e $1 ]]; then
        /bin/mkdir -m 0750 "$1"
      fi
      if [[ -L $1 || ! -d $1 || ! -O $1 || ! -G $1 || ! -w $1 ]]; then
        echo "Unsafe runner directory: $PWD/$1" >&2
        exit 1
      fi
    }
    for name in "$@"; do
      ${checkSlot} "$name"
      cd -P "${workRoot}/$name"
      [[ $PWD == "${workRoot}/$name" ]] || { echo "Expected physical mount at ${workRoot}/$name" >&2; exit 1; }
      ensure .
      ensure _tool
      ensure _temp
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
  slotLauncherName = "nix-config-github-runner-image-slot";
  slotLauncherPath = "/run/current-system/sw/bin/${slotLauncherName}";
  # A slot can wait for a JIT config across a disconnection. Recheck at
  # the actual listener boundary, including the slot's inherited cwd.
  startListener = shell.writeShellScript "start-github-runner-listener" ''
    set -eu
    ${checkSlot} "''${RUNNER_ROOT##*/}"
    [[ . -ef $RUNNER_ROOT ]] || { echo "Lost runner directory: $RUNNER_ROOT" >&2; exit 1; }
    exec ${getExe' runner "Runner.Listener"} "$@"
  '';
  startSlot = shell.writeShellScript "start-github-runner-slot" ''
    set -eu
    slot=''${RUNNER_ROOT##*/}
    ${slotStorage} "$slot"
    # A slot runs one job at a time and restarts after it, so whatever an ended
    # job left here is garbage that would keep its memory, read-only folders
    # included. Without the mount only root can write in ${memoryRoot}.
    memory=${memoryRoot}/$slot
    /bin/chmod -RP u+rwX "$memory" 2>/dev/null || true
    if /bin/rm -rf "$memory" && /bin/mkdir -m 0700 "$memory"; then
      export CI_MEMORY_TMPDIR=$memory
    else
      echo "GitHub runner storage: the next job runs without $memory" >&2
    fi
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
  # - taskpolicy -c utility (utility QoS): removed. Its replacement, -d
  #   utility, lowered only their disk I/O, until 2026-12-21. macOS holds
  #   utility I/O back while normal-priority I/O is active, and agent work
  #   runs at normal priority. Under ten agent sessions, archiving about 7,600
  #   small files from Data took 5.6 s at normal priority and had not
  #   finished after 4 min 23 s at utility. A gate bundle that takes about 7 s
  #   hit its 5 minute limit. Leave runners at the default disk priority,
  #   like agent work.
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
      environment = rec {
        HOME = slot.root;
        RUNNER_ROOT = slot.root;
        # No TMPDIR: jobs keep the internal /private/tmp. Test PostgreSQL
        # data under TMPDIR on the image took 3.6-4.2 s to set up instead of
        # 1.5-2.3 s, and every database lane timed out (2026-12-20). A job
        # step that writes a lot of short-lived data sets TMPDIR to
        # CI_MEMORY_TMPDIR (startSlot) itself. Large builds would fill it.
        RUNNER_TEMP = "${slot.root}/_temp";
        RUNNER_TOOL_CACHE = "${slot.root}/_tool";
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
          ''/bin/wait4path /nix/var/nix && exec ${slotLauncherPath} "$0"''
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
  ) slots;

  home-manager.users.${local.user} =
    { config, ... }:
    let
      log = "${config.home.homeDirectory}/Library/Logs/${agentName}.log";
    in
    {
      # Mounts the slots at login, and when Data arrives later. An agent, not a
      # daemon: after a restart macOS refused a root daemon the images
      # (sandboxd, 2026-12-30: "rejected approval request from bash for
      # kTCCServiceSystemPolicyRemovableVolumes"). An agent runs under
      # nix-agent-launcher (./agent-launcher.nix), which has that permission in
      # the owner's session. macOS holds the launcher responsible for its root
      # child too: under sudo, that child could open an image (2026-12-30).
      launchd.agents.github-runner-storage = {
        enable = true;
        config = {
          ProgramArguments = [ "${attachStorage}" ];
          RunAtLoad = true;
          StartOnMount = true;
          # Retry only after a failed attach; a successful run stays stopped.
          KeepAlive.SuccessfulExit = false;
          ThrottleInterval = 60;
          StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/github-runner-storage.log";
        };
      };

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
