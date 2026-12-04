{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  # Where package and tool caches live, from the ignored local.nix (a path on an
  # external volume is machine-specific). Null leaves every cache at its default.
  cacheDirectory = local.cacheDirectory or null;
  enabled = cacheDirectory != null;
  cacheDir = name: "${cacheDirectory}/${name}";

  # Agents leave a temp copy or build directory behind for every task,
  # worktree and review, and nothing removed them. On 2026-10-18 the cache
  # volume filled (134 MB free of 1.8 TB) mid-build: 621 GB of Rust build
  # output in per-task and per-worktree target directories under `rust/`
  # (not set here; repositories and agents point CARGO_TARGET_DIR there) and
  # 585 GB under `tmp/`. Delete an entry once no file inside it has been read
  # or written for a week, so anything still in use is kept. Caches are mostly
  # read, not written, so modification time alone is not enough; this volume
  # records read times (atime moved on a plain read, checked 2026-10-18). The
  # test looks at every file, not the directory's own date, which only moves
  # when its direct children change.
  #
  #   tmp/*            each temp entry, except the agent root below
  #   tmp/claude-UID/*/*  one Claude Code session or task inside a project folder
  #   rust/*/*         one build directory, so an active sibling is kept
  pruneDays = 7;
  pruneCaches = shell.writeShellApplication {
    name = "prune-caches";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.findutils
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
      # and a CI VM's disk went read-only. So: restore the owner's write bit
      # inside the entry first (chmod -R does not follow symlinks), and count
      # what still fails instead of stopping.
      prune() {
        local entry
        for entry in "$@"; do
          [ -e "$entry" ] || continue
          if [ -z "$(find "$entry" -type f \( -atime -${toString pruneDays} -o -mtime -${toString pruneDays} \) -print -quit 2>/dev/null)" ]; then
            chmod -R u+w -- "$entry" 2>/dev/null || true
            if rm -rf -- "$entry"; then
              deleted=$((deleted + 1))
            else
              failed=$((failed + 1))
            fi
          fi
        done
      }
      shopt -s nullglob dotglob
      for entry in "$root"/tmp/*; do
        [ "$(basename "$entry")" = "$agents" ] || prune "$entry"
      done
      prune "$root/tmp/$agents"/*/*
      prune "$root"/rust/*/*
      echo "$(date -u +%FT%TZ) prune-caches: deleted $deleted entries untouched for ${toString pruneDays} days, $failed could not be removed"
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
      PUPPETEER_CACHE_DIR = cacheDir "puppeteer";
      UV_CACHE_DIR = cacheDir "uv";
      HOMEBREW_CACHE = cacheDir "homebrew";
      CARGO_HOME = cacheDir "cargo";
      RUSTUP_HOME = cacheDir "rustup";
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
    '';

    # `run` preserves Home Manager's dry-run behavior.
    home.activation.ensureCacheDirectories = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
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
        ]
      }
      run mkdir -p -m 700 ${lib.escapeShellArg (cacheDir "tmp")}
    '';
  };
}
