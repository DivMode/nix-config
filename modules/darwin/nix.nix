{ inputs, lib, ... }:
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
  nix.settings.extra-substituters = [ "https://cache.numtide.com" ];
  nix.settings.extra-trusted-public-keys = [
    "niks3.numtide.com-1:DTx8wZduET09hRmMtKdQDxNNthLQETkc/yaX7M4qK0g="
  ];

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
  # Public reports of syspolicyd hangs after store optimisation:
  # - github.com/cameronraysmith/vanixiets/pull/3202: after a nightly optimise
  #   relinked binaries, a burst of executions at display wake saturated
  #   syspolicyd and blocked authd, then the WindowServer main thread. Its
  #   explanation is that relinking bumps ctime and discards syspolicyd's cached
  #   scan verdict.
  # - github.com/nix-darwin/nix-darwin/issues/1307: syspolicyd opens
  #   /nix/store/.links. A commenter who saw socketfilterfw hold .links open
  #   suggests that resolving a hard-linked binary can land on its .links alias
  #   and walk that directory.
  # The crash report does not record which directory those threads were
  # reading. Both mechanisms, and the link from the optimise run to the hang,
  # are hypotheses backed by the timing above.
  #
  # `nix store optimise` can still be run by hand; given the above, reboot
  # afterwards.
  nix.optimise.automatic = false;
}
