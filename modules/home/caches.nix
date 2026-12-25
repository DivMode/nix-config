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
  #                    sessions started without CLAUDE_CODE_TMPDIR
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
  pruneCaches = shell.writeShellApplication {
    name = "prune-caches";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.findutils
      pkgs.gnugrep
    ];
    text = ''
      root=${lib.escapeShellArg cacheDirectory}
      agents="claude-$(id -u)"
      deleted=0
      failed=0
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
        [ -e "$2" ] && [ -z "$(find "$2" \( -mtime "-$1" -o -type f -atime "-$1" \) -print -quit 2>/dev/null)" ]
      }
      prune() {
        local entry days=$1
        shift
        for entry in "$@"; do
          if idle "$days" "$entry"; then remove "$entry"; fi
        done
      }
      prune_sessions() {
        local entry size
        for entry in "$@"; do
          idle ${toString pruneLargeDays} "$entry" || continue
          size=$(du -sk -- "$entry" 2>/dev/null | cut -f1) || true
          if [ "''${size:-0}" -gt 1048576 ] || idle ${toString pruneDays} "$entry"; then
            remove "$entry"
          fi
        done
      }
      shopt -s nullglob dotglob
      for entry in "$root"/tmp/*; do
        [ "$(basename "$entry")" = "$agents" ] || prune ${toString pruneDays} "$entry"
      done
      prune_sessions "$root/tmp/$agents"/*/* "/private/tmp/$agents"/*/*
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
      echo "$(date -u +%FT%TZ) prune-caches: deleted $deleted entries untouched for ${toString pruneDays} days (builds and large sessions: ${toString pruneLargeDays}) or built for a deleted worktree, $failed could not be removed"
      [ "$failed" -eq 0 ]
    '';
  };
in
{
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
      PUPPETEER_CACHE_DIR = cacheDir "puppeteer";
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
      # uid, so both point at the same real 0700 directory created below.
      TMPDIR = cacheDir "tmp";
      CLAUDE_CODE_TMPDIR = cacheDir "tmp";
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
          inherit (config.home.sessionVariables) CARGO_HOME RUSTUP_HOME TMPDIR;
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
        ProgramArguments = [ (lib.getExe pruneCaches) ];
        StartCalendarInterval = [
          {
            Hour = 4;
            Minute = 15;
          }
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

      # Home Manager links files only under the home directory, so the link and
      # this check are made here. Only a link made below is ours to replace.
      cargoConfig=${lib.escapeShellArg (cacheDir "cargo/config.toml")}
      if [[ ( -e "$cargoConfig" || -L "$cargoConfig" ) && "$(readlink "$cargoConfig")" != ${builtins.storeDir}/*-cargo-config.toml ]]; then
        echo "Refusing to replace $cargoConfig, which nix-config did not create. Declare the settings you need in modules/home/caches.nix, move the file away and activate again." >&2
        exit 1
      fi
    '';

    # `run` preserves Home Manager's dry-run behavior.
    # Before the launch agents: kache's starts at once and needs these.
    home.activation.ensureCacheDirectories =
      lib.hm.dag.entryBetween [ "setupLaunchAgents" ] [ "writeBoundary" ]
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
          run mkdir -p -m 700 ${lib.escapeShellArg (cacheDir "tmp")}
          run ln -sfn ${cargoConfig} ${lib.escapeShellArg (cacheDir "cargo/config.toml")}
        '';
  };
}
