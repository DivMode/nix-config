{
  config,
  lib,
  local,
  orbstack,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  vms = lib.mapAttrs mkVm (local.ciRunnerVms or { });
  vmList = lib.attrValues vms;
  supported = pkgs.stdenv.hostPlatform.isDarwin && pkgs.stdenv.hostPlatform.isAarch64;
  enabled = supported && vmList != [ ];
  machineNamePattern = "[a-zA-Z0-9][a-zA-Z0-9_.-]*";

  supervisor = pkgs.callPackage ./ci-runner-supervisor/package.nix { };

  slotHelper = ''
    #!/bin/bash
    set -euo pipefail
    export LC_ALL=C

    die() {
      echo "ci-runner-slot: $*" >&2
      exit 1
    }
    positive_integer() {
      [[ "$1" =~ ^[1-9][0-9]*$ ]]
    }
    greater_than() {
      [[ ''${#1} -gt ''${#2} || ( ''${#1} -eq ''${#2} && "$1" > "$2" ) ]]
    }
    slot_paths() {
      local suffix=""
      if [[ "$1" != 1 ]]; then
        suffix="-$1"
      fi
      directory="/opt/actions-runner$suffix"
      unit="github-runner$suffix.service"
    }
    unit_state() {
      local status=0 state
      state=$(systemctl is-active "$unit") || status=$?
      case "$status" in
        0|3|4) [[ -n "$state" ]] && printf '%s\n' "$state" ;;
        *) return "$status" ;;
      esac
    }
    show_slot() {
      local state presence=absent
      slot_paths "$1"
      state=$(unit_state)
      if [[ -d "$directory" ]]; then
        presence=present
      fi
      printf '%s %s %s\n' "$1" "$state" "$presence"
    }
    require_inactive() {
      local state
      state=$(unit_state)
      case "$state" in
        active|activating|deactivating) die "$unit is $state" ;;
      esac
    }

    [[ "$EUID" == 0 ]] || die "must run as root"
    number="''${2-}"
    positive_integer "$number" || die "expected a positive slot number or count"
    # Activation uses the same lock while it installs slots 2 through N.
    exec 9>/run/ci-runner-reconcile.lock
    flock 9
    slot_paths "$number"
    case "$1" in
      status)
        [[ "$#" == 2 ]] || die "usage: status <count>"
        if greater_than "$number" 9223372036854775807; then
          die "count exceeds the supported integer range"
        fi
        for ((index = 1; index <= number; index++)); do
          show_slot "$index"
        done
        for path in /opt/actions-runner-*; do
          [[ -d "$path" ]] || continue
          index="''${path##*/actions-runner-}"
          positive_integer "$index" || continue
          greater_than "$index" "$number" || continue
          show_slot "$index"
        done
        ;;
      start)
        [[ "$#" == 2 ]] || die "usage: start <slot>"
        # The first slot's stamp can arrive before activation updates later units.
        if [[ ! -d "$directory" ]] ||
          ! grep -Fxq "Environment=CI_RUNNER_JIT_CONFIG=/run/ci-runner/jit-$number" "/etc/systemd/system/$unit"; then
          die "$unit is not provisioned for JIT"
        fi
        require_inactive
        umask 077
        # The runner reads its config as the runner user: OrbStack resets
        # LoadCredential= for every service in its LXC guests
        # (/run/systemd/system/service.d/zzz-lxc-service.conf, 2026-12-03).
        install -d -m 711 /run/ci-runner
        credential="/run/ci-runner/jit-$number"
        temporary=$(mktemp /run/ci-runner/.jit.XXXXXX)
        trap 'if [[ -e "$temporary" ]]; then unlink "$temporary"; fi' EXIT
        cat > "$temporary"
        [[ -s "$temporary" ]] || die "empty JIT config"
        # The listener tries .runner_migrated before the JIT settings
        # (actions/runner v2.338.2 Runner.cs), so clear the migrated pair too.
        rm -f -- "$directory/.runner" "$directory/.credentials" "$directory/.credentials_rsaparams" \
          "$directory/.runner_migrated" "$directory/.credentials_migrated"
        chown runner:runner "$temporary"
        mv -fT "$temporary" "$credential"
        if ! systemctl start --no-block "$unit"; then
          unlink "$credential"
          die "could not start $unit"
        fi
        ;;
      stop)
        [[ "$#" == 2 ]] || die "usage: stop <slot>"
        systemctl stop "$unit"
        ;;
      remove)
        if [[ "$#" != 3 ]] || ! positive_integer "$3" || ! greater_than "$number" "$3"; then
          die "remove requires a slot above the desired count"
        fi
        require_inactive
        rm -f -- "/etc/systemd/system/$unit" "/etc/systemd/system/multi-user.target.wants/$unit"
        systemctl daemon-reload
        if [[ -d "$directory" ]]; then
          rm -r -- "$directory"
        fi
        ;;
      *) die "expected status, start, stop or remove" ;;
    esac
  '';

  inherit (orbstack) orb;
  requireOrb = ''
    if [ ! -x ${orb} ]; then
      echo "error: OrbStack is required at ${orb} (install the orbstack cask)" >&2
      exit 1
    fi
  '';
  mkVm =
    instance: cfg:
    let
      guest = "${orb} -m ${instance} -u root -w /";
      orbRunning = ''
        orb_running() {
          local machines
          machines=$(${orb} list --running --quiet) || return 1
          grep -qxF -- ${instance} <<< "$machines"
        }
      '';
      guestSetup = ''
        ${requireOrb}
        ${orbRunning}
        in_running_guest() {
          # "orb -m ... test -e /run/ci-runner-provisioned" moved a
          # stopped probe to Running. Let launchd start and provision it.
          orb_running || return 1
          ${guest} "$@"
        }
      '';
      runnerName = cfg.name or instance;
      requestedRunners = cfg.runners or 1;
      runnerCount =
        if builtins.isInt requestedRunners && requestedRunners > 0 then
          requestedRunners
        else
          throw "ciRunnerVms.runners must be a positive integer";
      runners = lib.genList (
        index:
        let
          suffix = if index == 0 then "" else "-${toString (index + 1)}";
        in
        {
          name = "${runnerName}${suffix}";
          directory = "/opt/actions-runner${suffix}";
          service = "github-runner${suffix}";
          slot = toString (index + 1);
        }
      ) runnerCount;
      firstRunner = builtins.head runners;
      labels = [
        "self-hosted"
        "Linux"
        "ARM64"
      ]
      ++ (cfg.labels or [ "mac-vm" ]);
      agentName = "ci-runner-vm-${instance}";
      startName = "nix-config-${agentName}-start";
      supervisorAgentName = "ci-runner-supervisor-${instance}";
      supervisorLog = "${config.home.homeDirectory}/Library/Logs/${supervisorAgentName}.log";
      checkArgs = [
        "--gh"
        (lib.getExe pkgs.gh)
        "--repository"
        cfg.repository
        "--name"
        runnerName
        "--runners"
        (toString runnerCount)
      ];

      # GitHub's Linux arm64 runner. The runner updates itself after it registers,
      # so this pin only decides what a new VM starts from.
      runnerVersion = "2.338.2";
      runnerSha256 = "670adb2f268fe21dcbb58b3db0e0aa9d5b3bddfe2c651481336e561ff86de945";

      # The GitHub CLI that CI steps call. Not the distribution's package: Ubuntu
      # 26.04 ships gh 2.46, which lacks `gh api --slurp` (added in 2.48), and on
      # 2026-11-15 a deploy gate that pages through the API with it failed closed
      # on this runner (`GitHub API failed`, gh printing its usage).
      ghVersion = "2.104.0";
      ghSha256 = "cb34cefc6f4e77b90731374a2b737516bb8f3033c6ca46aa949e5344f68069e3";

      # Optional `nix = true`: multi-user Nix with flakes, for job steps that
      # call `nix shell` or `nix develop`. It comes from Ubuntu's own packages
      # (nix-setup-systemd, which pulls nix-bin: Nix 2.34.3 in 26.04), so dpkg
      # makes the install idempotent and resumable; the release tarball's
      # installer refused to rerun after an interruption. `nix` lands in
      # /usr/bin, already on the runner's PATH. Flakes are enabled for the
      # runner through NIX_CONFIG rather than in /etc/nix/nix.conf, which is a
      # dpkg conffile. A running runner picks up a unit change at its next
      # start: provisioning never restarts a runner that may be running a job,
      # so switching `nix` on for online runners takes an idle restart of each.
      nixEnabled = cfg.nix or false;
      nixUnitEnvironment = lib.optionalString nixEnabled ''
        Environment="NIX_CONFIG=experimental-features = nix-command flakes"
      '';

      # Optional `jobTmp = "8GiB"`: each runner gets its own /tmp in memory
      # with this size limit. systemd mounts it when the runner starts and
      # drops it when the runner stops, and a runner takes one job per start.
      # So every job starts with an empty /tmp, and a job that fills it gets
      # "No space left on device" alone. Programs may run from it.
      #
      # Without the option all runners share the /tmp of Ubuntu 26.04
      # (tmp.mount). That is in memory too, but its limit was 75 GiB in a
      # machine with `memory = "40GiB"` (2026-12-22), and files that a job
      # leaves there use the machine's memory until it restarts.
      #
      # PrivateTmp= would not work: OrbStack resets it for every service in its
      # guests (/run/systemd/system/service.d/zzz-lxc-service.conf). Docker
      # runs outside the unit, so a container that mounts a path under /tmp
      # sees the machine's /tmp, not the job's.
      jobTmpUnit = lib.optionalString (cfg ? jobTmp) ''
        TemporaryFileSystem=/tmp:mode=1777,size=${sizeMiB "jobTmp"}M
      '';

      # Runs as root inside the guest after Docker provisioning. Idempotent:
      # each step checks for its own result.
      provisionRunner = runner: ''
        #!/bin/bash
        set -eux -o pipefail

        id runner >/dev/null 2>&1 || useradd --create-home --shell /bin/bash runner
        usermod --append --groups docker runner
        ${lib.optionalString nixEnabled ''
          # The Nix daemon's socket directory is 770 root:nix-users
          # (/usr/lib/tmpfiles.d/nix-daemon.conf in nix-setup-systemd).
          usermod --append --groups nix-users runner
        ''}

        # What CI steps expect on a runner host beyond Docker, git and curl.
        packages="jq unzip zip python3-pip python3-venv"
        missing=""
        for package in $packages; do
          dpkg -s "$package" >/dev/null 2>&1 || missing="$missing $package"
        done
        if [ -n "$missing" ]; then
          apt-get update
          # shellcheck disable=SC2086
          DEBIAN_FRONTEND=noninteractive apt-get install -y $missing
        fi

        if [ "$(/usr/local/bin/gh --version 2>/dev/null | awk 'NR==1 {print $3}')" != "${ghVersion}" ]; then
          archive=/tmp/gh.tar.gz
          curl -fsSL -o "$archive" \
            "https://github.com/cli/cli/releases/download/v${ghVersion}/gh_${ghVersion}_linux_arm64.tar.gz"
          echo "${ghSha256}  $archive" | sha256sum -c -
          tar -xzf "$archive" -C /tmp
          install -m 755 "/tmp/gh_${ghVersion}_linux_arm64/bin/gh" /usr/local/bin/gh
          rm -r "$archive" "/tmp/gh_${ghVersion}_linux_arm64"
        fi

        dir=${runner.directory}
        # The marker is written last, so an install interrupted anywhere (download,
        # dependencies, ownership) is redone on the next boot instead of skipped.
        if [ ! -f "$dir/.installed" ]; then
          mkdir -p "$dir"
          archive=/tmp/actions-runner.tar.gz
          curl -fsSL -o "$archive" \
            "https://github.com/actions/runner/releases/download/v${runnerVersion}/actions-runner-linux-arm64-${runnerVersion}.tar.gz"
          echo "${runnerSha256}  $archive" | sha256sum -c -
          tar -xzf "$archive" -C "$dir"
          rm "$archive"
          "$dir/bin/installdependencies.sh"
          chown -R runner:runner "$dir"
          touch "$dir/.installed"
        fi

        # Each runner's work directory is its own btrfs subvolume, so it has its
        # own tree root lock and its own fsync log. With 20 runners in one
        # subvolume, about 37 of 60 sampled D-state processes waited in
        # btrfs_read_lock_root_node and 8 in wait_log_commit (/proc/<pid>/wchan,
        # 2026-11-28), while the VM's CPU stayed 72-79% idle. The unit runs this
        # before each start, when no job can be using the directory. A directory
        # from before is reflink-copied in, so its checkout and tools stay warm.
        # Every runner unit runs the helper, so replace it whole, never in place.
        helper=$(mktemp /usr/local/sbin/.ci-runner-work-subvolume.XXXXXX)
        cat > "$helper" <<'SUBVOLUME'
        #!/bin/bash
        # Converting is only an optimisation: whenever it cannot be done safely
        # now, start the runner on the directory as it is and try next start.
        set -euo pipefail
        work="$1" new="$1.new" old="$1.old"
        # A btrfs subvolume's top directory is always inode 256. Checking the
        # path itself avoids "subvolume show", which lists every subvolume and
        # fails when another runner deletes one at the same time.
        is_subvolume() {
          [ "$(stat -c %i "$1" 2>/dev/null)" = 256 ]
        }
        if is_subvolume "$work" && [ ! -e "$old" ]; then
          exit 0
        fi
        skip() {
          echo "not converting $work now: $1" >&2
          exit 0
        }
        command -v btrfs >/dev/null || skip "btrfs-progs is not installed yet"
        # A job container that outlived a crashed runner, in any state but
        # exited, keeps the old directory mounted.
        containers=$(docker ps -q --filter status=created --filter status=running \
          --filter status=restarting --filter status=paused --filter status=removing) ||
          skip "docker ps failed"
        # Inspected one by one: on a busy machine other runners' containers
        # exit between "docker ps" and "docker inspect", which then says
        # exactly "error: no such object: <id>" (runner 5, 2026-11-28). Only that
        # whole answer means the container is gone and holds no mount; any other
        # output, such as an unreachable daemon, leaves it unknown.
        mounts=""
        for container in $containers; do
          if inspected=$(docker inspect --format '{{range .Mounts}}{{println .Source}}{{end}}' "$container" 2>&1); then
            mounts+="$inspected"$'\n'
          elif [ "$inspected" != "error: no such object: $container" ]; then
            skip "the mounts of container $container could not be read"
          fi
        done
        if grep -qF -- "$work" <<< "$mounts"; then
          skip "it is mounted in a container"
        fi
        # A conversion stopped between its two renames: put the original back,
        # over the empty work directory the runner may have made since.
        if [ -d "$old" ] && ! is_subvolume "$work"; then
          if [ -e "$work" ]; then
            rm -r "$work"
          fi
          mv -T "$old" "$work"
        fi
        if ! is_subvolume "$work"; then
          if is_subvolume "$new"; then
            btrfs subvolume delete "$new"
          fi
          btrfs subvolume create "$new"
          if [ -d "$work" ]; then
            cp -a --reflink=auto "$work/." "$new/"
          fi
          chown runner:runner "$new"
          if [ -d "$work" ]; then
            mv -T "$work" "$old"
          fi
          mv -T "$new" "$work"
        fi
        # Also finishes a removal a previous start did not complete.
        if [ -e "$old" ]; then
          rm -r "$old"
        fi
        SUBVOLUME
        chmod 755 "$helper"
        mv -f "$helper" /usr/local/sbin/ci-runner-work-subvolume

        cat > /etc/systemd/system/${runner.service}.service <<'UNIT'
        [Unit]
        Description=GitHub Actions runner
        After=network-online.target docker.service
        Wants=network-online.target

        [Service]
        ${nixUnitEnvironment}${jobTmpUnit}User=runner
        # Every runner on a machine shares the runner user's HOME, and rustup
        # is not safe for concurrent use (rust-lang/rustup#988, open): two jobs
        # installing one toolchain into /home/runner/.rustup at once failed with
        # "could not rename 'downloaded' file" (2026-11-28). So each runner keeps
        # its toolchains in its own work subvolume, about 1.3 GB per runner that
        # uses Rust. Cargo locks its own package cache, so CARGO_HOME stays shared.
        Environment=RUSTUP_HOME=${runner.directory}/_work/_rustup
        WorkingDirectory=${runner.directory}
        # "-" and the 5-minute limit: a failed or stalled conversion never keeps
        # the runner from starting. A 2.4 GB, 39k-file work directory copies in
        # well under that; the start limit stays above it.
        ExecStartPre=-+/usr/bin/timeout 5m /usr/local/sbin/ci-runner-work-subvolume ${runner.directory}/_work
        TimeoutStartSec=10min
        Environment=CI_RUNNER_JIT_CONFIG=/run/ci-runner/jit-${runner.slot}
        ExecStart=/usr/local/sbin/ci-runner-jit
        ExecStopPost=+/usr/bin/rm -f /run/ci-runner/jit-${runner.slot}
        Restart=no
        UNIT
        # Units from persistent registration were enabled at boot.
        rm -f -- /etc/systemd/system/multi-user.target.wants/${runner.service}.service
        systemctl daemon-reload
      '';

      # Reconcile after the first runner is provisioned. Serialize installations
      # with each other and with the supervisor's guest commands.
      reconcileGuestText = ''
        #!/bin/bash
        set -euo pipefail
        exec 9>/run/ci-runner-reconcile.lock
        flock 9
        ${lib.concatMapStrings provisionRunner (builtins.tail runners)}
      '';
      reconcileGuest = pkgs.writeText "${instance}-reconcile-runners.sh" reconcileGuestText;
      reconcile = shell.writeShellApplication {
        name = "nix-config-${agentName}-reconcile";
        text = ''
          # Home Manager's activation PATH omits the system tools used below.
          export PATH="$PATH:/usr/bin:/bin:/usr/sbin:/sbin"
          ${guestSetup}
          for _ in $(seq 180); do
            if in_running_guest grep -qx ${provisionStamp} /run/ci-runner-provisioned 2>/dev/null; then
              break
            fi
            sleep 10
          done
          in_running_guest grep -qx ${provisionStamp} /run/ci-runner-provisioned || {
            echo "error: ${instance} did not finish provisioning within 30 minutes" >&2
            exit 1
          }
          in_running_guest sudo bash < ${reconcileGuest}
        '';
      };
      reconcileCommand = "${reconcile}/bin/nix-config-${agentName}-reconcile";

      cpus = toString (lib.toIntBase10 (toString (cfg.cpus or 0)));
      sizeMiB =
        option:
        let
          value = cfg.${option};
          parts = if builtins.isString value then builtins.match "([1-9][0-9]*)(GiB|MiB)" value else null;
          size = lib.toInt (builtins.elemAt parts 0) * (if builtins.elemAt parts 1 == "GiB" then 1024 else 1);
        in
        # OrbStack 2.2.5 `create --memory 768`: "memory limit must be at least 1 GiB".
        if parts == null || size < 1024 then
          throw "ciRunnerVms.${instance}.${option} must be at least 1 GiB, specified in whole GiB or MiB"
        else
          toString size;
      memoryMiB = if cfg ? memory then sizeMiB "memory" else "0";
      createArgs = lib.escapeShellArgs (
        [ "--isolated" ]
        ++ lib.optionals (cfg ? cpus) [
          "--cpus"
          cpus
        ]
        ++ lib.optionals (cfg ? memory) [
          "--memory"
          memoryMiB
        ]
        ++ [
          "ubuntu"
          instance
        ]
      );

      # `orb config show` prints dotted names as machine."example.ci".cpu.
      machineConfig =
        if lib.hasInfix "." instance then ''machine."${instance}"'' else "machine.${instance}";

      # The marker on tmpfs says this boot's provisioning reached its end, and
      # holds a stamp of the script that wrote it. Reconcile and the supervisor
      # wait for this script's stamp, not merely for the file: right after an
      # activation the previous script's marker can still be there, before the
      # relaunched agent has removed it.
      provisionStamp = builtins.substring 0 16 (builtins.hashString "sha256" orbProvisionBody);
      orbProvision = pkgs.writeText "${instance}-orbstack-provision.sh" (
        orbProvisionBody
        + ''
          echo ${provisionStamp} > /run/ci-runner-provisioned
        ''
      );
      orbProvisionBody = ''
        #!/bin/bash
        set -euo pipefail
        if [ -e /run/ci-runner-provisioned ]; then
          unlink /run/ci-runner-provisioned
        fi
        # A dpkg run cut off by a reboot leaves its journal dirty, and APT then
        # refuses every install below; this finishes it, and does nothing on a
        # clean system. Other cuts mid-install (a half-unpacked package, a
        # dependency pair split between unpacks) are not repaired here. A
        # machine holds only caches, so the recovery is to recreate it: remove
        # its ciRunnerVms entry and activate (that removes its agent), `orb
        # delete` it, restore the entry and activate again.
        DEBIAN_FRONTEND=noninteractive dpkg --configure -a

        # OrbStack 2.2.5 adds Mac tool links and a login PATH hook even in an
        # isolated machine. Leave them out of runner shells. Running
        # mac /usr/bin/true returned "dial: no such file or directory".
        for tool in mac macctl; do
          if [ "$(readlink "/usr/local/bin/$tool")" = "/opt/orbstack-guest/bin/$tool" ]; then
            unlink "/usr/local/bin/$tool"
          fi
        done
        profile=/etc/profile.d/999-orbstack.sh
        if [ "$(readlink "$profile")" = /opt/orbstack-guest/etc/profile-late ]; then
          unlink "$profile"
        fi

        # The OrbStack Ubuntu image lacks the Git and jq packages.
        if ! command -v git >/dev/null || ! command -v jq >/dev/null; then
          apt-get update
          DEBIAN_FRONTEND=noninteractive apt-get install -y git jq
        fi
        # The runner units' work-subvolume helper needs btrfs-progs, but runs
        # without it (it skips converting), so a failed download must not stop
        # provisioning. Installed here only: this runs once per boot, outside
        # reconcile's lock, so a second apt-get in provisionRunner could race
        # it for the APT lock.
        if ! command -v btrfs >/dev/null; then
          if ! { apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y btrfs-progs; }; then
            echo "warning: btrfs-progs not installed; runner work directories stay unconverted" >&2
          fi
        fi
        # Install rootful Docker with CDI and the containerd image store.
        if ! command -v docker >/dev/null; then
          export DEBIAN_FRONTEND=noninteractive
          curl -fsSL https://get.docker.com | sh
        fi
        daemon_config=/etc/docker/daemon.json
        desired_config=$(mktemp)
        trap 'unlink "$desired_config"' EXIT
        if [ -f "$daemon_config" ]; then
          cat "$daemon_config"
        else
          echo '{}'
        fi | jq -S '
          .features.cdi = true
          | .features["containerd-snapshotter"] = true
          # The free space in a machine is the free space of the internal Mac volume
          # (/System/Volumes/Data) that holds the data of OrbStack: on 2026-12-01
          # `df /` in a guest showed 6.1G free while `btrfs filesystem usage /` showed
          # 701 GiB unallocated, and that volume had 6.3 GiB free. With no builder
          # settings, BuildKit sized its policy from that disk ("docker buildx
          # inspect": reserved 17.7 GiB, max used 138.8 GiB), and the reserved floor
          # let the build cache hold 22.5 GB while gates failed with ENOSPC. Bound it:
          # keep at most 12 GiB, trim towards 4 GiB whenever less than 20 GiB is free
          # (the sizes below are binary units). Cache records shared with a tagged
          # image are never pruned, so this caps growth rather than shrinking them.
          | .builder.gc.enabled = true
          | .builder.gc.defaultReservedSpace = "4GB"
          | .builder.gc.defaultMaxUsedSpace = "12GB"
          | .builder.gc.defaultMinFreeSpace = "20GB"
          # Restarting dockerd to apply a change here must not stop the CI job
          # containers running in it. This takes effect from the restart that
          # first applies it, so that one restart still stops running jobs.
          | .["live-restore"] = true
        ' > "$desired_config"
        if ! cmp -s "$desired_config" "$daemon_config"; then
          install -D -m 644 "$desired_config" "$daemon_config"
          systemctl restart docker.service
        fi
        systemctl enable --now docker.service

        # A gate sets LANG=en_US.UTF-8 and runs initdb, whose collation depends
        # on the locale existing. `locale -a` lists a generated one as en_US.utf8.
        generated_locales=$(locale -a)
        if ! grep -qiE '^en_US\.utf-?8$' <<< "$generated_locales"; then
          if ! dpkg -s locales >/dev/null 2>&1; then
            apt-get update
            DEBIAN_FRONTEND=noninteractive apt-get install -y locales
          fi
          locale-gen en_US.UTF-8
        fi
        ${lib.optionalString nixEnabled ''
          # Here, once per boot, for the same APT lock reason as btrfs-progs
          # above.
          nix_package=$(dpkg -s nix-setup-systemd 2>/dev/null || true)
          if ! grep -qx 'Status: install ok installed' <<< "$nix_package"; then
            apt-get update
            DEBIAN_FRONTEND=noninteractive apt-get install -y nix-setup-systemd
          fi
          # The package enables and starts nix-daemon.service itself; its socket
          # unit then refuses to listen ("Socket service nix-daemon.service
          # already active"), so this ensures the service, not the socket.
          systemctl enable --now nix-daemon.service
        ''}
        helper=$(mktemp /usr/local/sbin/.ci-runner-slot.XXXXXX)
        printf '%s' ${lib.escapeShellArg slotHelper} > "$helper"
        chmod 755 "$helper"
        mv -f "$helper" /usr/local/sbin/ci-runner-slot

        helper=$(mktemp /usr/local/sbin/.ci-runner-jit.XXXXXX)
        cat > "$helper" <<'JIT'
        #!/bin/bash
        set -euo pipefail
        ACTIONS_RUNNER_INPUT_JITCONFIG=$(cat "$CI_RUNNER_JIT_CONFIG")
        export ACTIONS_RUNNER_INPUT_JITCONFIG
        exec ./run.sh
        JIT
        chmod 755 "$helper"
        mv -f "$helper" /usr/local/sbin/ci-runner-jit

        ${provisionRunner firstRunner}
      '';
      start = shell.writeShellApplication {
        name = startName;
        runtimeInputs = [ pkgs.jq ];
        text = ''
          ${requireOrb}
          ${orb} start
          machine_info() {
            ${orb} list --format json | jq -c --arg name ${instance} '.[] | select(.name == $name)'
          }
          machine=$(machine_info)
          if [ -z "$machine" ]; then
            ${orb} create ${createArgs}
            machine=$(machine_info)
          fi
          if [ -z "$machine" ] || ! jq -e '.config.isolated and (.config.forward_ssh_agent == false)
                                  and ((.config.mounts // []) | length == 0)' <<< "$machine" >/dev/null; then
            echo "error: OrbStack machine ${instance} must be isolated with no host mounts or SSH agent forwarding" >&2
            exit 1
          fi

          # OrbStack 2.2.5 applied config set live: the probe's cpu.max and
          # memory.max changed to 200000 100000 and 4294967296 with the same PID 1.
          # Zero shares the global limit (docs.orbstack.dev/machines#resource-limits).
          current=$(${orb} config show)
          for setting in cpu=${cpus} memory_mib=${memoryMiB}; do
            key=${lib.escapeShellArg machineConfig}."''${setting%%=*}"
            value="''${setting#*=}"
            if ! grep -Fxq -- "$key: $value" <<< "$current"; then
              ${orb} config set "$key" "$value"
            fi
          done

          ${orbRunning}
          if ! orb_running; then
            ${orb} start ${instance}
          fi
          ${guest} bash < ${orbProvision}
          # A reboot can finish between polls. Its tmpfs marker is gone.
          while orb_running && ${guest} test -e /run/ci-runner-provisioned; do sleep 60; done
        '';
      };

    in
    {
      inherit
        start
        agentName
        reconcileCommand
        supervisorAgentName
        ;
      runnerNames = map (runner: runner.name) runners;
      agent = {
        enable = true;
        config = {
          ProgramArguments = [ "${start}/bin/${startName}" ];
          RunAtLoad = true;
          KeepAlive = true;
          ThrottleInterval = 60;
          ProcessType = "Interactive";
          EnvironmentVariables.PATH = "/usr/bin:/bin:/usr/sbin:/sbin";
          StandardOutPath = "${config.home.homeDirectory}/Library/Logs/${agentName}.log";
          StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/${agentName}.log";
        };
      };
      supervisorAgent = {
        enable = true;
        config = {
          ProgramArguments = [
            (lib.getExe supervisor)
            "run"
            "--instance"
            instance
            "--orb"
            orb
            "--provision-stamp"
            provisionStamp
            "--log"
            supervisorLog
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
            PATH = "/usr/bin:/bin:/usr/sbin:/sbin";
            HOME = config.home.homeDirectory;
          };
          # The supervisor opens supervisorLog itself for each line, so newsyslog
          # can rotate it (modules/darwin/log-rotation.nix). launchd keeps this
          # copy open only for what bypasses that: a panic, say.
          StandardOutPath = supervisorLog;
          StandardErrorPath = supervisorLog;
        };
      };
      checkCommand = lib.escapeShellArgs (
        [
          (lib.getExe supervisor)
          "check"
        ]
        ++ checkArgs
      );
    };

  # Run each check as a separate process so an error stays local to
  # that machine while the others are still attempted.
  checkAll = shell.writeShellApplication {
    name = "nix-config-ci-runner-vm-check";
    text = ''
      status=0
      ${lib.concatStringsSep "\n" (
        lib.mapAttrsToList (instance: vm: ''
          if ${vm.checkCommand}; then
            :
          else
            echo ${lib.escapeShellArg "error: runner check failed for VM ${instance}"} >&2
            status=1
          fi
        '') vms
      )}
      exit "$status"
    '';
  };

  # Removed entries kept taking jobs after their agents were unloaded (2026-11-28, #311).
  retireCiRunnerVms = lib.mkIf supported (
    lib.hm.dag.entryBetween [ "reconcileCiRunnerVms" ] [ "setupLaunchAgents" ] ''
      # Names are matched as newline-framed substrings, not with `grep <<<`:
      # activation runs under Nix's bash, whose here-strings can block forever
      # on a pipe it fills itself when macOS's pipe memory is short.
      retireCiRunnerVms() (
        local state="$ci_runner_state" declared="$ci_runner_declared" machine running temporary="" status=0
        local -a removed=()
        trap 'if [[ -n "$temporary" && -e "$temporary" ]]; then unlink "$temporary"; fi' EXIT
        record() {
          mkdir -p -- "''${state%/*}"
          temporary=$(mktemp "$state.XXXXXX")
          printf '%s' "$1" > "$temporary"
          mv -fT -- "$temporary" "$state"
          temporary=""
        }

        if [[ -f "$state" ]]; then
          while IFS= read -r machine; do
            [[ "$machine" =~ ^${machineNamePattern}$ ]] || continue
            [[ $'\n'"$declared" == *$'\n'"$machine"$'\n'* ]] || removed+=("$machine")
          done < "$state"
        fi

        if (( ''${#removed[@]} )); then
          # Keep the removed names recorded beside the declared ones until each
          # is stopped, so a failed stop leaves this activation's machines and
          # the unstopped ones tracked for the next run.
          record "$declared$(printf '%s\n' "''${removed[@]}")"$'\n'
          running=$'\n'"$(${orb} list --running --quiet)"$'\n' || {
            echo "error: could not list running OrbStack machines" >&2
            exit 1
          }
          for machine in "''${removed[@]}"; do
            if [[ "$running" == *$'\n'"$machine"$'\n'* ]] && ! ${orb} stop "$machine"; then
              echo "error: could not stop OrbStack machine $machine" >&2
              status=1
            fi
          done
          [[ "$status" == 0 ]] || exit "$status"
        fi
        record "$declared"
      )

      ci_runner_state="$HOME/.local/state/nix-config/ci-runner-vms"
      ci_runner_declared=${
        lib.escapeShellArg (lib.concatMapStrings (name: "${name}\n") (builtins.attrNames vms))
      }
      if [[ -n "$ci_runner_declared" || -s "$ci_runner_state" ]]; then
        run retireCiRunnerVms
      fi
    ''
  );

  # Linux CI runners, each for its own repository in a VM on this Mac. The
  # repository's jobs are Linux containers, several of them amd64-only, so they
  # cannot run on the macOS runners (../darwin/github-runners.nix). The guest
  # is arm64 with Rosetta registered through binfmt: arm64 binaries run
  # natively, amd64 containers under Rosetta.
  #
  # OrbStack uses isolated machines without Mac integration, SSH agent
  # forwarding or automatic port forwards (./orbstack.nix).
  # OrbStack machines share its Linux kernel rather than booting their own.
  #
  # It starts at login and stays up (launchd KeepAlive). After any restart,
  # power loss included, it is offline until the owner enters the password at
  # the Mac. A LaunchDaemon would start no sooner: FileVault is on
  # (`fdesetup status`), so the data volume holding /Library/LaunchDaemons
  # stays locked until that password, and entering it also logs the owner in
  # (no DisableFDEAutoLogin in com.apple.loginwindow; `last` shows the
  # 2026-12-13 10:48 boot and console login in the same minute). The
  # supervisor also needs the owner's gh login in the login keychain and
  # OrbStack, which runs in the owner's session.
  #
  # OrbStack returns unused memory to macOS. In the 2026-11-27 Lima VZ
  # measurement, the guest freed 23.7 GB of page cache while `top -o cmprs`
  # showed its host process staying at 40G MEM and 64-70G CMPRS for a minute.
  runnerConfig = lib.mkIf enabled {
    assertions = [
      {
        assertion = builtins.all (instance: builtins.match machineNamePattern instance != null) (
          builtins.attrNames vms
        );
        message = "ciRunnerVms keys must be instance names (alphanumeric first, then alphanumeric, dot, underscore or hyphen).";
      }
      {
        assertion =
          let
            names = lib.concatMap (vm: vm.runnerNames) vmList;
          in
          builtins.length (lib.unique names) == builtins.length names;
        message = "CI runner VM names must be distinct; set a unique name for each VM.";
      }
    ];
    # Provision additional slots without changing the VM start agent.
    home.activation.reconcileCiRunnerVms = lib.hm.dag.entryAfter [ "setupLaunchAgents" ] ''
      ci_runner_status=0
      ${lib.concatStringsSep "\n" (
        lib.mapAttrsToList (instance: vm: ''
          if ! run ${vm.reconcileCommand}; then
            echo ${lib.escapeShellArg "error: could not reconcile runners in VM ${instance}"} >&2
            ci_runner_status=1
          fi
        '') vms
      )}
      if [ "$ci_runner_status" -ne 0 ]; then
        exit "$ci_runner_status"
      fi
    '';
    home.packages = map (vm: vm.start) vmList ++ [ checkAll ];
    launchd.agents = lib.listToAttrs (
      lib.concatMap (vm: [
        (lib.nameValuePair vm.agentName vm.agent)
        (lib.nameValuePair vm.supervisorAgentName vm.supervisorAgent)
      ]) vmList
    );
  };
in
{
  config = lib.mkMerge [
    runnerConfig
    { home.activation.retireCiRunnerVms = retireCiRunnerVms; }
  ];
}
