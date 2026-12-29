{
  config,
  inputs,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  # `kache` and the `kache-engine` it needs. Links, because a normal package
  # build strips programs, which breaks their signatures.
  kache = pkgs.runCommand "kache" { meta.mainProgram = "kache"; } ''
    mkdir -p $out/bin
    ln -s ${inputs.kache}/{kache,kache-engine} $out/bin/
  '';
  # Where package and tool caches live, from the ignored local.nix (a path on an
  # external volume is machine-specific). Null leaves every cache at its default.
  cacheDirectory = local.cacheDirectory or null;
  enabled = cacheDirectory != null;
  cacheDir = name: "${cacheDirectory}/${name}";

  # Temp files of agent sessions and shells, on the Studio's internal volume.
  # Every read of the external one can wait for macOS's permission service: on
  # 2026-12-26 opens under /Volumes stalled for 84 minutes. Sessions and shells
  # kept their temp files there too, so a command that needed nothing else from
  # that volume stood still with them. The travel Mac keeps one directory, `tmp`
  # in its cache directory.
  #
  # A directory of its own, marked as ours when activation creates it, because
  # prune-caches deletes what is idle in it. A short path, because a Unix
  # socket's may have 104 bytes at most.
  isolated = enabled && (local.host or "example-mac") == "example-mac";
  scratch = "${local.homeDirectory}/.agent-scratch";
  scratchMarker = "${scratch}/.nix-config";
  externalScratch = cacheDir "tmp";

  # The launcher of `claude` (./development.nix) reads this at every start. A
  # session keeps what it started with, so a rebuild never moves the files of
  # one that is running.
  #
  # Session files hold whole builds: on 2026-12-25 they had left the internal
  # volume, which also holds macOS's swap, 36 GB. While it is short of room they
  # go to the external volume, if ../darwin/volume-watch.nix, which only reads
  # its own report here, says that one answers. Temp files of shells and browsers
  # never do. TMPDIR is set for the programs Claude starts without a shell that
  # reads the session variables below.
  scratchFloorGiB = 64;
  scratchFloorKiB = toString (scratchFloorGiB * 1024 * 1024);
  agentScratch = ''
    if [[ -z "''${CLAUDE_CODE_TMPDIR-}" && ! -L ${lib.escapeShellArg scratch} && -f ${lib.escapeShellArg scratchMarker} ]]; then
      export AGENT_TMPDIR=${lib.escapeShellArg scratch}
      export TMPDIR="$AGENT_TMPDIR" CLAUDE_CODE_TMPDIR="$AGENT_TMPDIR"
      free=$(/bin/df -k "$AGENT_TMPDIR" | /usr/bin/awk 'NR == 2 { print $4 }') || free=
      if [[ -n "$free" && "$free" -lt ${scratchFloorKiB} ]] && /run/current-system/sw/bin/volume-watch status > /dev/null 2>&1; then
        CLAUDE_CODE_TMPDIR=${lib.escapeShellArg externalScratch}
        echo "claude: under ${toString scratchFloorGiB} GiB free on the internal volume, so this session's files go to $CLAUDE_CODE_TMPDIR" >&2
      fi
    fi
  '';

  # Cargo's settings for every build, linked to CARGO_HOME/config.toml below.
  # Each workspace compiles in a directory of its own under `rust/`: Cargo
  # replaces the braces with a hash of the workspace's path, as `ab/cdef...`,
  # and prune-caches deletes that directory once it is idle. Only what was asked
  # for (programs, libraries, examples) goes to the workspace's own `target/`,
  # which disappears with its worktree. Until 2026-12-22 a hand-made config.toml
  # sent every build to one `rust/target`. Two worktrees of a repository
  # overwrote each other's programs there, and it was never idle, so it had
  # grown to 106 GB.
  #
  # A file and not the variable CARGO_BUILD_BUILD_DIR, for two reasons. An open
  # app hands its shells __HM_SESS_VARS_SOURCED, which makes them skip new
  # variables until the app restarts. And a repository's own .cargo/config.toml
  # overrides this file, but could not override a variable.
  #
  # Cargo has this setting since 1.91. An older one ignores it and keeps
  # everything in `target/` (1.88.0, tried 2026-12-22). A program without
  # CARGO_HOME, such as one started from the Dock that does not ask a login shell
  # for its environment, never reads this file and builds in `target/` as well.
  cargoConfig = (pkgs.formats.toml { }).generate "cargo-config.toml" {
    build.build-dir = cacheDir "rust/{workspace-path-hash}";
  };

  # Agents leave a temp copy or build directory behind for every task,
  # worktree and review, and nothing removed them. On 2026-10-18 the cache
  # volume filled (134 MB free of 1.8 TB) mid-build: 621 GB of Rust build
  # output in per-task and per-worktree target directories under `rust/`
  # (repositories and agents point CARGO_TARGET_DIR there, beside the build
  # directories of cargoConfig above) and 585 GB under `tmp/`. Delete an entry
  # once nothing inside it has been read or written for a week, or for three
  # days where the list below says so. The test looks at everything inside, not
  # only at the directory's own date, which only moves when its direct children
  # change. Read times help little: macOS moves them on the first read after a
  # write and not again (tried on both volumes, 2026-12-25). A build that was
  # only run, never rebuilt, for that long is deleted and has to be built again.
  #
  #   tmp/*            each temp entry, except the agent root below
  #   tmp/claude-UID/*/*  one Claude Code session or task inside a project folder;
  #                    after three days if it holds over 1 GB, because sessions
  #                    leave about 30 GB a day (2026-12-25) and most of it is
  #                    build output of a few. The same under /private/tmp, for
  #                    sessions started without CLAUDE_CODE_TMPDIR. In `scratch`
  #                    above after one day: the internal volume has less room.
  #                    Never while the session runs
  #   rust/*/*         one workspace's build directory (`rust/ab/cdef...`), or one
  #                    profile of a CARGO_TARGET_DIR (`rust/target-x/debug`), so
  #                    an active sibling is kept. After three days, because
  #                    kache (below) restores what a later build needs: on
  #                    2026-12-25 98 of 331 GB had been idle that long
  #
  # Some repositories write the worktree a build directory belongs to into its
  # `.gate-worktree`. Once that worktree is gone nothing can build there again,
  # so the directory goes the same night instead of days later. On 2026-12-22
  # ten of them held 48 GB, all under a week old, with 5 GB of the volume free.
  pruneDays = 7;
  pruneLargeDays = 3;
  pruneLargeScratchDays = 1;
  # On 2026-12-29 the Studio had under 200 MiB free after its nightly
  # cleanup. Over 200 GiB of per-workspace builds had no file written
  # in a day. Check between nightly runs while there is still room to build.
  reserveGiB = 256;
  pruneCaches = shell.writeShellApplication {
    name = "prune-caches";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.findutils
      pkgs.gnugrep
      pkgs.jq
    ];
    text = ''
      root=${lib.escapeShellArg cacheDirectory}
      agents="claude-$(id -u)"
      deleted=0
      failed=0
      # Set while in `scratch`: there, what cannot be examined is kept. The older
      # directories hold unreadable leftovers of tests, which remove() handles.
      strict=
      unknown=0
      ${lib.optionalString isolated ''
        # Keep a single launchd job so a slow deletion cannot overlap the
        # nightly run. Catch up on wake if the previous attempt is a day old.
        last="$HOME/Library/Logs/prune-caches.last"
        # GNU touch -h cannot create a file. Create it once without clobbering
        # an existing path, so the first hourly run only checks free space.
        if [[ ! -e "$last" ]]; then (set -C; : > "$last"); fi
        [[ -f "$last" && ! -L "$last" ]] || exit 1
        fresh=$(find "$last" -mmin -1440 -print)
        if [[ ''${1-} == --scheduled && $(date +%H) != 04 && -n "$fresh" ]]; then
          free_kib() { /bin/df -Pk "$root" | /usr/bin/awk 'NR == 2 {print $4}'; }
          free=$(free_kib)
          reserve=${toString (reserveGiB * 1024 * 1024)}
          [[ "$free" =~ ^[0-9]+$ && "$free" -lt "$reserve" ]] || exit 0
          # Only Cargo's marked, hashed build directories. Reads can keep
          # them past the nightly cutoff. Skip open files and take Cargo's
          # locks without waiting. Keep the locks and all user checkouts.
          shopt -s nullglob
          for profile in "$root"/rust/??/??????????????/{debug,release}; do
            [[ -d "$profile" ]] || continue
            (
              cd -P "$profile" || exit 1
              [[ "$PWD" == "$profile" && -f ../CACHEDIR.TAG ]] || exit 0
              for lock in .cargo-lock .cargo-build-lock .cargo-artifact-lock; do
                [[ -f "$lock" && ! -L "$lock" ]] || exit 0
              done
              exec 7<.cargo-lock 8<.cargo-build-lock 9<.cargo-artifact-lock
              for fd in 7 8 9; do /usr/bin/lockf -s -t 0 "$fd" || exit 0; done
              recent=$(find . -xdev \( -name .git -o -type f -mtime -1 \) -print -quit) || exit 1
              [[ -z "$recent" ]] || exit 0
              # A runner can start without Cargo while another profile is
              # being pruned. Check now, excluding our own cwd and locks.
              owner=$BASHPID
              open=$(
                cd / || exit 1
                exec 7<&- 8<&- 9<&-
                /usr/sbin/lsof -nP -F n -p "^$owner" |
                  /usr/bin/awk -v root="n$profile" 'index($0, root) == 1'
              ) || exit 1
              [[ -z "$open" ]] || exit 0
              find . -xdev -mindepth 1 ! -path './.cargo*-lock' -delete || exit 1
            ) || failed=$((failed + 1))
            remaining=$(free_kib)
            [[ "$remaining" =~ ^[0-9]+$ && "$remaining" -lt "$reserve" ]] || break
          done
          echo "$(date -u +%FT%TZ) prune-caches: low space, $free KiB free before, $(free_kib) after, $failed failures"
          exit "$((failed != 0))"
        fi
        # A failed nightly run must not retry broad deletion every hour.
        touch -h "$last"
      ''}
      # One entry that cannot be removed must not end the run. Tools leave
      # read-only directories behind (a tmp/ scene store from 2026-10-28 was
      # mode 0555), where `rm -rf` cannot unlink the files; the failure then
      # stopped every run from 2026-10-30 on with exit 1, nothing was pruned
      # for four weeks, and on 2026-11-25 the volume was full (4.9 GB free)
      # and a CI VM's disk went read-only. So: restore the owner's access
      # inside the entry first (-P, because plain chmod -R follows an entry that
      # is itself a symlink, and sessions leave links into worktrees here), and
      # count what still fails instead of stopping. The write bit alone is not
      # enough: rm has to read a directory to empty it, so a test's mode 0200
      # directory failed every run from 2026-12-10 to 2026-12-21.
      remove() {
        chmod -RP u+rwX -- "$1" 2>/dev/null || true
        if rm -rf -- "$1"; then
          deleted=$((deleted + 1))
        else
          failed=$((failed + 1))
        fi
      }
      # Directories count by their own date as well: an open session has only
      # empty ones until it writes something. Not by read time, which this
      # search itself moves.
      idle() {
        local recent
        [ -e "$2" ] || return 1
        if ! recent=$(find "$2" \( -mtime "-$1" -o -type f -atime "-$1" \) -print -quit 2>/dev/null) && [ -n "$strict" ]; then
          unknown=$((unknown + 1))
          return 1
        fi
        [ -z "$recent" ]
      }
      prune() {
        local entry days=$1
        shift
        for entry in "$@"; do
          if idle "$days" "$entry"; then remove "$entry"; fi
        done
      }
      # Claude Code names a session's directory by its ID, and keeps a record of
      # each running one with its process.
      live=" "
      for record in "$HOME"/.claude/sessions/*.json; do
        read -r pid session < <(jq -r '"\(.pid) \(.sessionId)"' "$record" 2>/dev/null) || continue
        if kill -0 "$pid" 2>/dev/null; then live+="$session "; fi
      done
      prune_sessions() {
        local entry size days=$1
        shift
        for entry in "$@"; do
          [[ "$live" != *" $(basename "$entry") "* ]] || continue
          idle "$days" "$entry" || continue
          size=$(du -sk -- "$entry" 2>/dev/null | cut -f1) || true
          if [ "''${size:-0}" -gt 1048576 ] || idle ${toString pruneDays} "$entry"; then
            remove "$entry"
          fi
        done
      }
      # A link at either level could lead out of the temp directory. One further
      # down is only unlinked.
      prune_projects() {
        local project
        [ ! -L "$2" ] || return 0
        for project in "$2"/*; do
          [ -L "$project" ] || prune_sessions "$1" "$project"/*
        done
      }
      prune_tmp() {
        local entry
        for entry in "$2"/*; do
          case $(basename "$entry") in
            "$agents" | ${baseNameOf scratchMarker}) ;;
            *) prune ${toString pruneDays} "$entry" ;;
          esac
        done
        prune_projects "$1" "$2/$agents"
      }
      shopt -s nullglob dotglob
      # The internal volume first, so that it is done if the external one stalls.
      ${lib.optionalString isolated ''
        if [ ! -L ${lib.escapeShellArg scratch} ] && [ ! -L ${lib.escapeShellArg scratchMarker} ] && [ -f ${lib.escapeShellArg scratchMarker} ]; then
          strict=1
          prune_tmp ${toString pruneLargeScratchDays} ${lib.escapeShellArg scratch}
          strict=
        fi
      ''}
      prune_projects ${toString pruneLargeDays} "/private/tmp/$agents"
      prune_tmp ${toString pruneLargeDays} "$root/tmp"
      for marker in "$root"/rust/*/.gate-worktree; do
        # Repositories' own cleanup and kache's may delete one meanwhile.
        worktree=$(head -n 1 "$marker" 2>/dev/null) || continue
        [ -z "$worktree" ] || [ -e "$worktree" ] || remove "$(dirname "$marker")"
      done
      prune ${toString pruneLargeDays} "$root"/rust/*/*
      # iOS simulators keep every lock-screen preview they ever drew: 38 GB in
      # five days, 20 GB of it in one simulator (2026-12-25). The next start
      # draws them again (tried that day). Only while the simulator is off.
      for previews in "$HOME"/Library/Developer/CoreSimulator/Devices/*/data/Library/"Application Support"/PRBPosterExtensionDataStore; do
        simulator=''${previews#*/Devices/}
        if /usr/bin/xcrun simctl list devices | grep -F "''${simulator%%/*}" | grep -qF '(Shutdown)'; then
          remove "$previews"
        fi
      done
      echo "$(date -u +%FT%TZ) prune-caches: deleted $deleted entries untouched for ${toString pruneDays} days (builds and large sessions: ${toString pruneLargeDays}) or built for a deleted worktree, $failed could not be removed, $unknown could not be examined"
      [ "$failed" -eq 0 ]
    '';
  };
in
{
  options.nixConfig.agentScratch = lib.mkOption {
    type = lib.types.nullOr lib.types.lines;
    readOnly = true;
    default = if isolated then agentScratch else null;
    description = "Shell lines that give a new agent session its temp directories. Null leaves them as they are.";
  };

  # Package managers and browser-automation tools default their caches to the
  # home directory and nothing tells them otherwise. Measured 2026-09-02 on the
  # internal volume: Bun's install cache 7.1 GB, NuGet 7.0 GB, ~/.cache 6.9 GB
  # (Playwright 1.5 GB, Puppeteer 0.5 GB, uv 0.4 GB, project caches), Homebrew's
  # download cache 3.4 GB. Source checkouts already live on the external volume;
  # this points the caches there too, through each tool's documented variable.
  #
  # CARGO_HOME and RUSTUP_HOME move too (4.7 GB measured). cargo, rustc and
  # rustup themselves are the Nix-packaged rustup proxies on PATH, so the bin
  # directory under CARGO_HOME only matters for `cargo install`ed tools, which
  # is why it is appended to the session PATH. Relocating an existing
  # installation empties the toolchain list until the old directories are
  # synced across; do that before deleting them or every cargo gate breaks.
  # Chrome, Codex sessions, and SST's platform cache are application state
  # with no relocation knob.
  #
  # XDG_CACHE_HOME is set through Home Manager's own option so anything that
  # honours the XDG spec (uv, nix's eval cache, most Rust and Python tools)
  # follows without a per-tool variable.
  config = lib.mkIf enabled {
    # Home Manager only EXPORTS XDG_CACHE_HOME when xdg.enable is on; without
    # it, xdg.cacheHome changes where Home Manager's own modules write and
    # nothing else (verified 2026-09-02: the variable was absent from
    # hm-session-vars.sh with only cacheHome set).
    xdg.enable = true;
    xdg.cacheHome = cacheDir "xdg";
    # Home Manager's xdg module declares `home.file."${cacheHome}/.keep"`, and
    # file-type.nix strips only a "$HOME/" prefix from a target, so a cacheHome
    # outside home is linked under it: ~/Volumes/Data/Caches/xdg/.keep. That
    # stray ~/Volumes is what an app's folder picker shows when it starts at
    # home (T3 Code, 2026-11-30). The cache directory itself is on the volume.
    home.file."${cacheDir "xdg"}/.keep".enable = false;

    home.sessionVariables = {
      BUN_INSTALL_CACHE_DIR = cacheDir "bun";
      NUGET_PACKAGES = cacheDir "nuget/packages";
      # Playwright's browsers stay at its default, ~/Library/Caches/ms-playwright
      # on the internal volume. macOS treats the external cache volume as
      # removable, and Chromium build 1248's GPU helper is its own responsible
      # process, so opening its own executable there asks TCC for
      # kTCCServiceSystemPolicyRemovableVolumes for that path. On 2026-10-29
      # (unified log) the dialog opened at 04:15:05 while the screen was
      # locked (WindowServer: "Denying UserNotificationCenter the right to be in
      # front"), the helper's open() looped on EINTR, and every page that drew
      # hung until the dialog was answered at 13:06. The grant is per binary
      # path, so each new browser build would prompt again.
      #
      # Measured 2026-10-31 with GPU helpers attributed by pid: launched as
      # Playwright launches it, the internal-volume build makes no
      # RemovableVolumes or AllFiles check, external or internal TMPDIR and
      # working directory alike. In a real browser test its GPU helper still
      # makes one RemovableVolumes request per launch, for a file the logs do
      # not name. It is not the profile: the count was the same with TMPDIR on
      # the internal disk. That request reaches the system tccd with no user
      # session (auid 0) and fails at once ("forwardMessage error: Connection
      # invalid"), so no dialog is raised and nothing waits. Every launch that
      # night drew without one. The 10-29 request reached the user tccd, which
      # raised the dialog and blocked.
      #
      # So the internal volume does not always prevent the dialog: on 2026-12-22
      # build 1255, installed there, raised one that stood from 12:25:09 to
      # 13:00:34, and a release waited behind it (../darwin/release-socket.nix).
      #
      # On the Studio a browser no longer needs the external volume at all. On
      # 2026-12-26 Playwright's Chromium 1260 ran under a sandbox that killed any
      # of its processes that touched /Volumes. From a checkout there, with an
      # internal TMPDIR, it drew WebGL, traced, recorded video and downloaded, and
      # a Vitest Browser Mode test passed. With the external TMPDIR, where
      # Playwright puts the profile, neither started. A test that uploads a
      # fixture by its path still makes Chromium open the checkout
      # (../../ai/skills/testing/SKILL.md). Whether a browser began that day's
      # stall is not known.
      #
      # Puppeteer runs Chromium too, so on the Studio its browsers also stay at
      # their internal default, ~/.cache/puppeteer.
      UV_CACHE_DIR = cacheDir "uv";
      HOMEBREW_CACHE = cacheDir "homebrew";
      CARGO_HOME = cacheDir "cargo";
      RUSTUP_HOME = cacheDir "rustup";

      # Every worktree and agent task builds into its own target directory, so
      # each one recompiled every dependency: on 2026-12-08 `rust/` held
      # 208 GB in 195 target directories. kache restores compiler outputs
      # across target directories, as APFS clones of its store. Measured that
      # day with a debug `cargo build --locked` of BareDeck 5fc0db9 (496
      # crates) in two worktrees with fresh target directories: the second
      # took 2 s and 8 MB of new volume space against 20 s and 2.7 GB
      # uncached, and its 82 tests passed; the first took 29 s to fill the
      # store. sccache 0.15.0 with its defaults (SCCACHE_BASEDIRS unset) on
      # the same pair hit none of 489 Rust compiles: 25 s and 3.1 GB for the
      # second.
      #
      # KACHE_DISABLED=1 passes one command through uncached, and
      # KACHE_RUSTC_PATH_NORMALIZE=0 keeps caching but writes real source
      # paths into debug info (kache otherwise writes `/kache/...` there).
      # The wrapper is the profile's kache, not a store path, so a shell
      # opened before a rebuild and a garbage collection does not name a
      # deleted binary.
      #
      # The store and the scheduler are set in kache's own file, below, with
      # the launchd agent that runs its daemon. Per kache's configuration docs
      # the daemon also, by default: sweeps the store to its budget (5% of the
      # volume, at most 100 GiB); copies dependency units from another
      # checkout into a new target directory, but not into one of cargoConfig's,
      # whose `{workspace-path-hash}` it does not expand, so there each unit
      # comes from the store; at most once an hour, when the machine is
      # quiet, deletes target directories of deleted worktrees a day after
      # their last build and units no build used for 30 days. It finds unused
      # units by setting each fingerprint's read time just below its
      # modification time, so a target directory last written more than three
      # days ago, and since only read by no-op builds, looks unused to
      # prune-caches below from that marking until its next build. If prune-caches deletes
      # it then, the next build restores it from kache's store, or compiles
      # whatever the store has evicted.
      RUSTC_WRAPPER = "${config.home.profileDirectory}/bin/kache";
      # Gradle's wrapper distributions and dependency cache (~/.gradle by
      # default), which the Android build in android.nix fills by gigabytes.
      GRADLE_USER_HOME = cacheDir "gradle";

      # macOS gives each user a TMPDIR under /private/var/folders, on the
      # internal volume. On 2026-10-04 one release-publish script's mktemp work
      # directory put 8.1 GB there and left the volume with 1.1 GiB free. Node's
      # os.tmpdir(), Python's tempfile and `mktemp "$TMPDIR/x.XXXXXX"` follow
      # TMPDIR (verified in a fresh login shell). /usr/bin/mktemp with no template
      # or with -t does NOT: it still returns a path under /private/var/folders
      # (same check), and GNU mktemp is no substitute because it parses -t
      # differently. Claude Code does not follow TMPDIR either: it
      # reads CLAUDE_CODE_TMPDIR and otherwise uses /tmp (`JS()` in its 2.1.289
      # bundle), and it refuses a temp root that is a symlink or owned by another
      # uid. So on the travel Mac both point at the same real 0700 directory
      # created below, and on the Studio `agentScratch` above sets Claude's. A
      # Studio session from before that has only CLAUDE_CODE_TMPDIR, the external
      # directory, and its shells stay there with it. Releases also stay there
      # (../darwin/release-socket.nix).
      TMPDIR =
        if isolated then "\${AGENT_TMPDIR:-\${CLAUDE_CODE_TMPDIR:-${scratch}}}" else externalScratch;
    }
    // lib.optionalAttrs (!isolated) {
      PUPPETEER_CACHE_DIR = cacheDir "puppeteer";
      CLAUDE_CODE_TMPDIR = externalScratch;
    };

    home.sessionPath = [ (cacheDir "cargo/bin") ];

    # `kache stats`, `kache explain` and `kache gc` for inspecting the cache.
    home.packages = [ kache ];

    xdg.configFile."kache/config.toml".source = (pkgs.formats.toml { }).generate "kache-config.toml" {
      cache = {
        local_store = cacheDir "kache";
        # kache's scheduler makes compiles from every build sharing this store
        # queue for one memory-weighted pool of CPU-count slots, and lowers a
        # ceiling on it under memory pressure: halving at macOS's warning level
        # down to a quarter of the pool, one slot at critical
        # (docs/how-it-works/limits.mdx). Here membrake alone guards memory and
        # agent builds run side by side, so it is off; cache hits never waited
        # on it anyway. kache starts each real rustc in a process group of its
        # own (seen 2026-12-08 under `membrake exec`: every rustc led its own
        # group, its parent the wrapper in cargo's group); membrake measures
        # and freezes groups that descend from a job, so they stay guarded.
        scheduler = false;
      };
    };

    # kache's daemon, as its own `kache daemon install` would set it up. Without
    # it, a build that finds no daemon starts one that keeps that build's
    # environment for good. On 2026-12-22 the running one came from a
    # `nix develop` shell whose TMPDIR was gone, and most restores failed and
    # compiled again.
    #
    # The label is kache's: a build asks launchd for this job, instead of
    # starting a daemon itself, when `ninja.kunobi.kache.plist` exists and the
    # file above names the store the build uses (manages_instance_until in
    # src/service.rs, 2.5.1). The daemon exits once idle after that file
    # changes, and the next build starts it again.
    #
    # `kache daemon status` and `kache doctor` call this job outdated, because
    # its command starts with Home Manager's /bin/sh wrapper, and advise
    # `kache daemon install`. Don't: that replaces this job's file.
    launchd.agents.kache = {
      enable = true;
      config = {
        Label = "ninja.kunobi.kache";
        ProgramArguments = [
          (lib.getExe kache)
          "daemon"
          "run"
        ];
        EnvironmentVariables = {
          inherit (config.home.sessionVariables) CARGO_HOME RUSTUP_HOME;
          TMPDIR = externalScratch;
        };
        RunAtLoad = true;
        KeepAlive.SuccessfulExit = false;
        # Where `kache daemon status` looks for a failed start.
        StandardErrorPath = "${local.homeDirectory}/Library/Logs/kache/err.log";
      };
    };

    launchd.agents.prune-caches = {
      enable = true;
      config = {
        ProgramArguments = [ (lib.getExe pruneCaches) ] ++ lib.optional isolated "--scheduled";
        StartCalendarInterval = [
          ({ Minute = 15; } // lib.optionalAttrs (!isolated) { Hour = 4; })
        ];
        ProcessType = "Background";
        LowPriorityIO = true;
        StandardOutPath = "${local.homeDirectory}/Library/Logs/prune-caches.log";
        StandardErrorPath = "${local.homeDirectory}/Library/Logs/prune-caches.log";
      };
    };

    # Same shape as downloads.nix: refuse a symlink or file at the path, and
    # report an unmounted volume as such rather than as a permissions error.
    home.activation.validateCacheDirectory = lib.hm.dag.entryBefore [ "writeBoundary" ] ''
      cacheDirectory=${lib.escapeShellArg cacheDirectory}

      if [[ -L "$cacheDirectory" || ( -e "$cacheDirectory" && ! -d "$cacheDirectory" ) ]]; then
        echo "Cannot create $cacheDirectory because a symlink or non-directory already exists" >&2
        exit 1
      fi

      cacheParent=$(dirname "$cacheDirectory")
      if [[ ! -d "$cacheParent" ]]; then
        echo "Cannot create $cacheDirectory because $cacheParent does not exist; is that volume mounted?" >&2
        exit 1
      fi

      ${lib.optionalString isolated ''
        scratch=${lib.escapeShellArg scratch}
        if [[ -L "$scratch" || ( -e "$scratch" && ! -f ${lib.escapeShellArg scratchMarker} ) ]]; then
          echo "Refusing to use $scratch for temp files, which nix-config did not create. Move it away and activate again." >&2
          exit 1
        fi
      ''}
      # Home Manager links files only under the home directory, so the link and
      # this check are made here. Only a link made below is ours to replace.
      cargoConfig=${lib.escapeShellArg (cacheDir "cargo/config.toml")}
      if [[ ( -e "$cargoConfig" || -L "$cargoConfig" ) && "$(readlink "$cargoConfig")" != ${builtins.storeDir}/*-cargo-config.toml ]]; then
        echo "Refusing to replace $cargoConfig, which nix-config did not create. Declare the settings you need in modules/home/caches.nix, move the file away and activate again." >&2
        exit 1
      fi
    '';

    # `run` preserves Home Manager's dry-run behavior.
    # Before the launch agents: kache's starts at once and needs these. And
    # before the links: with them, new shells get the TMPDIR above.
    home.activation.ensureCacheDirectories =
      lib.hm.dag.entryBetween [ "linkGeneration" "setupLaunchAgents" ] [ "writeBoundary" ]
        ''
          run mkdir -p ${
            lib.escapeShellArgs [
              (cacheDir "xdg")
              (cacheDir "bun")
              (cacheDir "nuget/packages")
              (cacheDir "puppeteer")
              (cacheDir "uv")
              (cacheDir "homebrew")
              (cacheDir "cargo")
              (cacheDir "rustup")
              (cacheDir "kache")
              "${local.homeDirectory}/Library/Logs/kache"
            ]
          }
          run mkdir -p -m 700 ${lib.escapeShellArg externalScratch}
          ${lib.optionalString isolated ''
            run mkdir -p -m 700 ${lib.escapeShellArg scratch}
            run touch ${lib.escapeShellArg scratchMarker}
          ''}
          run ln -sfn ${cargoConfig} ${lib.escapeShellArg (cacheDir "cargo/config.toml")}
        '';
  };
}
