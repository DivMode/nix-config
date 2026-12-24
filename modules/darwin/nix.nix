{
  config,
  inputs,
  lib,
  pkgs,
  ...
}:
{
  nix.channel.enable = false;
  nix.settings.experimental-features = [
    "nix-command"
    "flakes"
  ];

  # numtide's binary cache, for the packages taken from the llm-agents input
  # (Herdr, ccstatusline, the Claude Code build recipe's dependencies). That
  # flake declares this cache and key in its own `nixConfig`, but a flake's
  # nixConfig is ignored for a non-trusted user, so without this every one of
  # those packages was compiled on this Mac — Herdr alone is a Rust build plus
  # a vendored Zig library, minutes of compile on each version change.
  # Measured 2026-09-17: only cache.nixos.org was configured, and
  # cache.numtide.com already answered 200 for the narinfo of llm-agents'
  # herdr-0.9.1 aarch64-darwin output.
  #
  # The cache only ever hits because llm-agents' nixpkgs input is NOT made to
  # follow this repository's: a store path is a hash of its inputs, so
  # `follows` would produce paths numtide never built. Do not add it.
  #
  # Trust: binaries are accepted only when signed by the key below, which is
  # the key the llm-agents flake itself publishes. This repository already
  # runs that flake's build recipes; trusting its signed builds of the same
  # recipes adds the cache operator, not a new author.
  #
  # Beside it is this repository's own cache (../../lib/binary-caches.nix), for
  # the programs that nobody else builds. A new Mac compiled them for 576
  # seconds, 419 of those on Bash, after downloading a Rust compiler (test Mac,
  # 2026-12-23; some ran at once). Its key signs only what GitHub built from the
  # public main branch.
  #
  # A new Mac's first build comes before this file reaches it, so
  # scripts/setup-mac.sh reads the same list.
  nix.settings = {
    inherit (import ../../lib/binary-caches.nix)
      extra-substituters
      extra-trusted-public-keys
      fallback
      ;
  };

  nix.registry.nixpkgs.flake = inputs.nixpkgs;

  # The Android SDK that ../home/android.nix composes. nixpkgs refuses to build
  # it until its license is accepted (androidenv's license.nix reads
  # `android_sdk.accept_license`), and marks every SDK component unfree. Both
  # are allowed for the Android SDK only: the predicate names exactly the
  # components that composition instantiates (each appears twice, once with an
  # `android-sdk-` prefix and once bare, measured 2026-10-08 by tracing
  # `lib.getName` through this predicate). A new component, such as the NDK,
  # fails evaluation naming itself until it is added here.
  nixpkgs.config = {
    android_sdk.accept_license = true;
    allowUnfreePredicate =
      pkg:
      builtins.elem (lib.getName pkg) [
        "android-sdk-build-tools"
        "android-sdk-cmdline-tools"
        "android-sdk-platform-tools"
        "android-sdk-platforms"
        "build-tools"
        "cmdline-tools"
        "platform-tools"
        "platforms"
      ];
  };

  # Garbage collection was never declared, so nothing ever removed anything:
  # measured 2026-09-02, /nix/store held 50.7 GB with 134 system generations
  # retained since the 2026-08-13 reset and 31.2 GB of dead paths
  # (`nix-store --gc --print-dead | xargs du -sck`), on an internal volume that
  # had 1.0 GB free. Weekly collection with a 7-day generation window keeps a
  # week of rollback targets and bounds the store.
  nix.gc = {
    automatic = true;
    interval = {
      Weekday = 0;
      Hour = 4;
      Minute = 0;
    };
    options = "--delete-older-than 7d";
  };

  # Collect with Nix 2.36, which can delete a Mac app that has been opened:
  # NixOS/nix#16626 stops root from changing the app's mode first, which macOS
  # refuses. With 2.35.6 a run on 2026-12-22 stopped at an old Ghostty.app
  # ("fchmodat ... Operation not permitted") with 56.5 GB of dead paths left.
  # Among them were paths from 5 to 12 December whose generations the Sunday run
  # of 20 December had already dropped, so that run probably stopped there too.
  # The job run with 2.36 the same day removed them all and exited 0.
  # Remove this once `nix.package` is 2.36 or newer.
  launchd.daemons.nix-gc.command = lib.mkForce "${pkgs.nixVersions.nix_2_36}/bin/nix-collect-garbage ${config.nix.gc.options}";

  # No scheduled store optimisation on macOS. It hard-links identical store
  # files through /nix/store/.links, one flat directory (559,144 entries,
  # 2026-12-13).
  #
  # Observed on 2026-12-13:
  # - The Sunday optimise run started at 04:15 and had written at least 8.6 GB
  #   by 04:52 (/Library/Logs/DiagnosticReports/nix_2026-12-13-045219_*.diag,
  #   coalition org.nixos.nix-optimise).
  # - syspolicyd logged no "Couldn't find a cached target ... during malware
  #   scan" between the 04:00 GC run and 04:18:11. From then it logged about
  #   1,000-2,500 per hour until the reboot (`log show`, process syspolicyd).
  # - At display wake, WindowServer's main thread waited on tccd, and tccd
  #   waited on syspolicyd. 30 syspolicyd threads, each with about 143 s of
  #   system time, sat in SecStaticCodeCreateWithPath -> CFBundle ->
  #   getdirentries64: 28 waiting on one kernel read-write lock, 2 running.
  #   watchdogd killed WindowServer after 40 s, ending the session
  #   (WindowServer-2026-12-13-104221.ips, symbolicated).
  # - After the reboot at 10:48 the scans stopped by 10:55.
  #
  # The same syspolicyd stack used 90 s of CPU at 00:41 on 2026-12-12
  # (syspolicyd_2026-12-12-004436_*.cpu_resource.diag). That was almost six
  # days after the previous Sunday run (nix_2026-12-06-041814_*.diag). The Mac
  # had not rebooted since 2026-12-05, so the state that run left behind seems
  # to last until a reboot.
  #
  # Public reports of the same .links directory walk, or of hangs after store
  # optimisation:
  # - github.com/automic-vault/automic-vault/issues/400 (macOS 27.0.1, about
  #   560,000 .links entries): a long-running process reported its executable
  #   as /nix/store/.links/<hash>, the name the kernel kept after the optimiser
  #   relinked the running binary, until a restart. Security then created a
  #   CFBundle for the parent directory and read every entry of .links:
  #   _CFBundleCreate -> _CFIterateDirectory -> __getdirentries64, the same
  #   CFBundle -> getdirentries64 tail seen here.
  # - github.com/kunchenguid/no-mistakes/issues/1674 (macOS 27.0.1, same
  #   reporter): tccd took 23 s for one privacy check for a daemon started from
  #   .links/<hash>; a byte-identical copy outside .links took 1.6 ms.
  # - github.com/nix-darwin/nix-darwin/issues/1307: syspolicyd froze the Mac
  #   after scheduled optimise runs; it stopped once the reporter turned off
  #   scheduled optimise and GC. A later commenter, whose socketfilterfw held
  #   .links open, fixed it by turning optimisation off and deleting
  #   /nix/store/.links.
  # - github.com/cameronraysmith/vanixiets/pull/3202: after a nightly optimise
  #   relinked binaries, a burst of executions at display wake saturated
  #   syspolicyd and blocked authd, then the WindowServer main thread. Its
  #   explanation is that relinking bumps ctime and discards syspolicyd's cached
  #   scan verdict.
  # The crash report here does not record which directory the syspolicyd
  # threads were reading, so the .links walk is a hypothesis, though it
  # matches the stack and the reboot behaviour above.
  nix.optimise.automatic = false;

  # Activation also empties /nix/store/.links, so no process can resolve to an
  # entry in a huge directory, even after a manual `nix store optimise`. The
  # directory is only the optimiser's index: store paths that already share
  # files stay hard-linked to each other, so the disk space saved so far is
  # kept. Nix recreates the empty directory whenever it opens the store
  # (LocalStore's constructor), and GC reads it to drop unused links.
  #
  # Deleting the entries changes the ctime of every deduplicated file; if the
  # vanixiets explanation holds, each such program gets one fresh malware scan
  # at its next launch. The step runs on `darwin-rebuild switch`, not at boot,
  # so after a manual optimise run a rebuild and then reboot: a process whose
  # executable already reports as .links/<hash> keeps that name until a
  # restart.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    if [ -n "$(/usr/bin/find /nix/store/.links -mindepth 1 -maxdepth 1 -print -quit 2>/dev/null)" ]; then
      echo "emptying the store optimisation index /nix/store/.links..."
      /usr/bin/find /nix/store/.links -mindepth 1 -maxdepth 1 -delete
      # BSD find reports a failed unlink on stderr but still exits 0.
      if [ -n "$(/usr/bin/find /nix/store/.links -mindepth 1 -maxdepth 1 -print -quit)" ]; then
        echo "/nix/store/.links still has entries after cleanup" >&2
        exit 1
      fi
    fi
  '';
}
