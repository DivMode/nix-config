{
  config,
  inputs,
  lib,
  local,
  osConfig,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (pkgs.stdenv.hostPlatform) system;

  # Claude Code updates ITSELF. This repository used to deliver it as a Nix
  # package, and every arrangement of that lagged: the Homebrew cask by days
  # (2026-08-13: cask 2.1.223 against upstream 2.1.231), llm-agents' packaging
  # by hours-to-a-day (2026-09-01: 2.1.252 against 2.1.257), and finally a
  # version pin this repository refreshed itself, which was current only as of
  # the last `nixup` — 2026-09-17 ran 2.1.269 with 2.1.276 published. A store
  # path cannot update itself, so the Nix package also had to switch Claude
  # Code's own updater off, and a status-line segment was written to replace
  # the notice that silenced. Anthropic ships several releases a week; chasing
  # that through a lock file is the wrong owner.
  #
  # So the binary is now Anthropic's native install, which lives in
  # ~/.local/share/claude/versions, is reached through ~/.local/bin/claude, and
  # keeps itself current in the background. That is application-owned mutable
  # state, the same footing as ChatGPT.app's Sparkle updates. What Nix still
  # owns is everything declarative AROUND it: this launcher is what `claude`
  # on PATH resolves to, and `programs.claude-code` in ../ai wraps it with the
  # `--plugin-dir` flags, so plugins, skills, agents and instructions still
  # come from the store. ~/.local/bin is deliberately not on the shell's PATH —
  # reaching the native binary directly would skip that wrapping. The launcher
  # appends it to the END of its own PATH only, because the client otherwise
  # warns on every `claude update` that the directory is missing and advises
  # prepending it in .zshrc, which is exactly the bypass. Last on PATH, it
  # shadows nothing: `claude` inside a session still resolves to the wrapper
  # (verified 2026-09-18; DISABLE_INSTALLATION_CHECKS does not silence it).
  #
  # The launcher must not set DISABLE_AUTOUPDATER; that variable is the whole
  # difference between this and what it replaced.
  #
  # Bootstrap: a machine with no native install gets one on first launch from
  # the hash-pinned seed binary below, by the same `claude install` step
  # Anthropic's own install script runs — but without piping an unpinned
  # script from the network into a shell. The seed only ever runs `install
  # latest`, so its version does not matter and nothing refreshes it; move
  # ./claude-code-bootstrap.json by hand only if an old seed ever stops being
  # able to install. URL template and platform tokens are Anthropic's release
  # bucket layout, the one llm-agents' claude-code recipe documents.
  claudeCodeBootstrap = builtins.fromJSON (builtins.readFile ./claude-code-bootstrap.json);
  claudeCodePlatform =
    {
      aarch64-darwin = "darwin-arm64";
      aarch64-linux = "linux-arm64";
      x86_64-linux = "linux-x64";
    }
    .${system};
  claudeCodeSeed =
    pkgs.runCommand "claude-code-seed-${claudeCodeBootstrap.version}"
      {
        src = pkgs.fetchurl {
          url = "https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases/${claudeCodeBootstrap.version}/${claudeCodePlatform}/claude";
          hash = claudeCodeBootstrap.hashes.${system};
        };
      }
      ''
        install -Dm755 $src $out/bin/claude
      '';
  claudeCode = shell.writeShellApplication {
    name = "claude";
    text = ''
      native="$HOME/.local/bin/claude"
      if [[ ! -x "$native" ]]; then
        echo "claude: no native install at $native; installing Anthropic's latest" >&2
        ${claudeCodeSeed}/bin/claude install latest >&2
        if [[ ! -x "$native" ]]; then
          echo "claude: the installer finished but $native is still missing" >&2
          exit 1
        fi
      fi
      export PATH="$PATH:$HOME/.local/bin"
      exec "$native" "$@"
    '';
  };

  # OpenAI's Codex CLI is the copy ChatGPT.app bundles, which the app's Sparkle
  # updater keeps current together with the app (the `chatgpt` cask in
  # ../darwin/homebrew.nix). Nix owns only this launcher, the same split as
  # `claude` above: the vendor owns the self-updating binary, and nothing here
  # pins a codex version. A Nix-packaged codex would be a second installation
  # beside the one the app runs, moving only when flake.lock does. Measured
  # 2026-10-01: the app bundled 0.159.2; locked nixpkgs (nixos-26.05) packaged
  # 0.146.0; llm-agents packaged 0.160.0.
  #
  # The path is the bundle's declared entrypoint: codex-cli/codex-package.json
  # reads `"entrypoint": "bin/codex"` (layoutVersion 1), and bin/codex is a
  # small sh script that resolves symlinks and execs
  # CodexCLI.app/Contents/MacOS/codex beside it. The app ships no installer for
  # a shell command: app.asar contains neither `/usr/local/bin/codex` nor
  # `.local/bin/codex`. Its sibling codex-path/ holds only an `rg` binary, and
  # ripgrep is already declared below, so that directory is not put on PATH.
  #
  # Exactly one thing provides `bin/codex`; never also install a codex package.
  codex = shell.writeShellApplication {
    name = "codex";
    text = ''
      bundled=/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex
      if [[ ! -x "$bundled" ]]; then
        echo "codex: ChatGPT.app's bundled CLI is missing at $bundled; the chatgpt cask in this configuration installs it" >&2
        exit 127
      fi
      exec "$bundled" "$@"
    '';
  };

  # Keep Bun on the stable upstream release while nixos-26.05 trails it.
  # The nixpkgs derivation selects `src` from `finalAttrs.passthru.sources`,
  # so replacing the archives here also updates `src`. The flag suppresses
  # the warning about overriding only `version`. Drop the override when
  # the locked nixpkgs catches up.
  bun = pkgs.bun.overrideAttrs (
    finalAttrs: previous: {
      __intentionallyOverridingVersion = true;
      version = "1.5.0";
      passthru = previous.passthru // {
        sources =
          lib.mapAttrs
            (
              _: asset:
              pkgs.fetchurl {
                url = "https://github.com/oven-sh/bun/releases/download/bun-v${finalAttrs.version}/bun-${asset.name}.zip";
                inherit (asset) hash;
              }
            )
            {
              aarch64-darwin = {
                name = "darwin-aarch64";
                hash = "sha256-8ZTCyXwYzzseVbW+hrzG8x2PthThltomaYbfRAJ+bmc=";
              };
              aarch64-linux = {
                name = "linux-aarch64";
                hash = "sha256-JPAjC8twdHz0iSAZeiK6TgV9Z2NjgaOnZLanf3Bi8Vk=";
              };
              x86_64-darwin = {
                name = "darwin-x64-baseline";
                hash = "sha256-SmgMZ8JTTq1GRUbvMvVBp03mVZeQ/5h24CnpN9DfxOw=";
              };
              x86_64-linux = {
                name = "linux-x64";
                hash = "sha256-qIJw1DASw90L9B8Zd691OFHDg7F5yImuHbqCLENTO44=";
              };
            };
      };
    }
  );

  # Grafana's kubectl-style CLI for dashboards, alerts, metrics, logs and
  # traces, agent-optimized. Rebuilt from the flake-pinned release tag rather
  # than taken from nixpkgs as-is: nixpkgs trails upstream badly — nixos-26.05
  # still packages 0.2.14 on 2026-08-27, against the v1.2.0 released
  # 2026-08-25 — and ../ai loads the SAME source's claude-plugin/ directory
  # into Claude Code, so the binary and the skills that describe it must move
  # together. The derivation is finalAttrs-style, so overriding version and src
  # recomputes the tag-dependent ldflags; vendorHash carries over until a Go
  # dependency changes, at which point the build fails with the new hash,
  # which scripts/update.sh reads from that failure and writes to the pin.
  #
  # Why it is declared at all: the work monorepo's health and alert-liveness
  # scripts spawn `gcx` from PATH and hard-exit without it. On 2026-08-16 its
  # absence on this machine read as a dead observability stack during a real
  # incident — a missing tool reading as a broken system, the expensive kind
  # of wrong.
  #
  # The release is named ONCE, by the tag on the gcx-src input in flake.nix:
  # the version here is read back from the lock's record of that tag, and the
  # Go vendor hash lives in ./gcx-pin.json. `scripts/update.sh` moves the tag
  # to the latest release and rewrites the hash when Go dependencies changed,
  # so neither is edited by hand. It builds with ./go.nix's toolchain, because
  # gcx raises its go.mod requirement faster than nixpkgs packages Go.
  gcxTag = (builtins.fromJSON (builtins.readFile ../../flake.lock)).nodes.gcx-src.original.ref;
  gcxPin = builtins.fromJSON (builtins.readFile ./gcx-pin.json);
  gcx =
    (pkgs.gcx.override { inherit (import ./go.nix { inherit lib pkgs; }) buildGoModule; }).overrideAttrs
      (old: {
        version = lib.removePrefix "v" gcxTag;
        src = inputs.gcx-src;
        inherit (gcxPin) vendorHash;
        meta = old.meta // {
          changelog = "https://github.com/grafana/gcx/releases/tag/${gcxTag}";
        };
      });

  # gh, wrapped so nothing posts a private name to a public repository: PR
  # and issue text never passes the pre-push hook. The public repositories are
  # the checkout local.nix declares as projects.nixconfig, which also holds the
  # guard scripts, and the projects it lists in publicProjects. With neither
  # there is nothing to guard and gh is installed as it is; but a publicProjects
  # entry that projects does not define, or publicProjects without
  # projects.nixconfig, would drop protection without a word, so the
  # assertions below refuse both (scripts/install-hooks.sh makes the same
  # refusal for the hooks). The wrapper comes first in the join, so its bin/gh
  # shadows the real one while completions and man pages still come from gh.
  # See scripts/gh-private-names-guard.sh.
  ghProjects = local.projects or { };
  ghPublicProjects = local.publicProjects or [ ];
  ghUndefinedProjects = lib.filter (name: !(ghProjects ? ${name})) ghPublicProjects;
  ghCheckout = ghProjects.nixconfig or null;
  ghPublicCheckouts = lib.concatMap (name: lib.optional (ghProjects ? ${name}) ghProjects.${name}) (
    lib.unique ([ "nixconfig" ] ++ ghPublicProjects)
  );
  ghGuard = shell.writeShellApplication {
    name = "gh";
    runtimeInputs = [ pkgs.git ];
    runtimeEnv = {
      GH_GUARD_REAL_GH = lib.getExe pkgs.gh;
      GH_GUARD_CHECKOUT = ghCheckout;
      GH_GUARD_CHECKOUTS = lib.concatStringsSep "\n" ghPublicCheckouts;
    };
    text = builtins.readFile ../../scripts/gh-private-names-guard.sh;
  };
  gh =
    if ghCheckout == null then
      pkgs.gh
    else
      pkgs.symlinkJoin {
        name = "gh-guarded-${pkgs.gh.version}";
        paths = [
          ghGuard
          pkgs.gh
        ];
      };

in
{
  options.nixConfig.claudeCode.package = lib.mkOption {
    type = lib.types.package;
    readOnly = true;
    default = claudeCode;
    description = ''
      The Claude Code launcher this configuration uses: it runs Anthropic's
      self-updating native install, bootstrapping it if absent. Declared here because
      this module owns portable developer tooling, but INSTALLED by
      `programs.claude-code` in ../ai, which wraps it with `--plugin-dir` to
      load plugins. Only one of them may install it, or they collide on
      bin/claude.
    '';
  };

  config = {
    assertions = [
      {
        assertion = ghUndefinedProjects == [ ];
        message = ''
          local.nix publicProjects names projects that `projects` does not
          define: ${lib.concatStringsSep ", " ghUndefinedProjects}.
          Each entry must be a key of `projects`; the private-name guard would
          otherwise leave that public repository unprotected without saying so.
        '';
      }
      {
        assertion = ghPublicProjects == [ ] || ghProjects ? nixconfig;
        message = ''
          local.nix lists publicProjects but `projects` has no `nixconfig`. The
          private-name guard runs from the nix-config checkout, so without it
          none of the public repositories would be protected. Add
          projects.nixconfig, the path of the nix-config checkout.
        '';
      }
    ];

    # Every activation re-asserts the private-name hooks, so a fresh clone of a
    # public repository is guarded from the next activation on. It runs the
    # pinned install-hooks.sh against the nix-config checkout.
    home.activation.installPrivateNameHooks = lib.mkIf (ghCheckout != null) (
      lib.hm.dag.entryAfter [ "writeBoundary" ] ''
        if [[ -e ${lib.escapeShellArg ghCheckout}/.git ]]; then
          PATH=${
            lib.makeBinPath [
              pkgs.git
              osConfig.nix.package
            ]
          }:$PATH \
            NIX_CONFIG_REPOSITORY=${lib.escapeShellArg ghCheckout} \
            NIX_CONFIG_LOCAL=${inputs.private}/local.nix \
            run ${shell.bash}/bin/bash ${../../scripts/install-hooks.sh}
        else
          warnEcho "No nix-config checkout at ${ghCheckout}; private-name hooks not installed"
        fi
      ''
    );

    # Portable workstation tools come from the flake-declared nixpkgs input. Git and Zsh
    # are installed by their Home Manager program modules in default.nix.
    home.packages =
      (with pkgs; [
        # The guarded gh from the let block: a let binding shadows `with pkgs`.
        gh
        fd
        jq
        just
        ripgrep
        mise
        rustup
        # Dependency gates that Rust repositories run locally through `just
        # check` (BareDeck since 2026-12-07: advisories, bans, licences,
        # sources; unused dependencies). Without them that recipe stopped at
        # "no such command: `deny`" on 2026-12-08.
        cargo-deny
        cargo-machete
        # Rust crates that vendor C/C++ (BoringSSL and friends, via *-sys build
        # scripts) shell out to cmake to compile it. Without it a from-scratch
        # cargo build of such a crate dies mid-gate with "is `cmake` not
        # installed?" — which surfaces only when a fresh worktree misses the
        # shared build cache, so it looks like a broken branch rather than a
        # missing tool. Declared here so it comes back with the machine.
        cmake
        # Docker CLIENT only — no daemon on this machine. Repo migration
        # gates provision ephemeral Postgres containers on a remote engine
        # via DOCKER_HOST=ssh://…, which needs just the local CLI. An
        # unmanaged copy predating this config was lost in the cutover and
        # first resurfaced 2026-08-17 as "docker: command not found" inside
        # a pre-push hook. Declared so it comes back with the machine.
        docker-client
        # GNU coreutils with the g- prefix (gtimeout, gdate, ...). Deploy
        # recipes wrap long-running steps in GNU `timeout`, which macOS does
        # not ship under any name; the prefixed build provides it as
        # `gtimeout` without shadowing the BSD userland the rest of the
        # system expects.
        coreutils-prefixed
        # Package manager and runtime for repositories that declare it in
        # `packageManager`. It was previously a global install, so nothing
        # restored it when this machine was rebuilt and every task that shells
        # out to `bun` failed with "command not found". Declared here for the
        # same reason as everything else: it comes back with the machine.
        #
        # nixpkgs rather than Homebrew. This is a portable CLI, and Homebrew in
        # this configuration owns only native and vendor casks — a formula needs
        # a documented nixpkgs incompatibility, which trailing the latest
        # release is not. The let block's override sets the version.
        bun
        # `promtool`, Prometheus's CLI only (the `cli` output, no server). A
        # repository's pre-push gate evaluates its production alert expression
        # with `promtool test rules` and, by design, never installs tools
        # during a push, so a missing promtool aborted an unrelated ship on
        # 2026-09-30 with "Executable not found in $PATH: \"promtool\"".
        prometheus.cli
        # Fetches subtitle and caption tracks, which is the only reliable way
        # to read a video's transcript from a shell: the pages are client-side
        # applications that serve a navigation shell to a plain fetch, the
        # unauthenticated caption endpoint returns nothing, and the third-party
        # transcript mirrors answer 403.
        yt-dlp
        # macOS ships no `flock`; it is a util-linux tool. Deploy scripts that
        # serialise themselves with a lock file need it, and without it they do
        # not fail cleanly — the one here reported a two-hour lock timeout,
        # while the actual error was `flock: command not found` on the line
        # below it. This is the standalone BSD-compatible implementation rather
        # than util-linux, which exists mainly for Linux.
        flock
        kubectl
        # Bare `pulumi` is only the CLI engine: its store path contains exactly
        # one executable, `bin/pulumi`. Every Pulumi program actually runs
        # inside a language host, a separate `pulumi-language-<runtime>`
        # process the engine looks for on PATH. Pulumi's own installer ships
        # the hosts with the engine; under Nix each is its own derivation, so
        # nothing here provided one and every TypeScript program — the
        # property-data repository's plain Pulumi stack — died before the first
        # resource with a missing language-host error (2026-08-15).
        #
        # `withPackages` is nixpkgs' sanctioned way to combine them, rather
        # than listing `pulumiPackages.pulumi-nodejs` beside the engine. It
        # builds a wrapper whose only executable is still `bin/pulumi`, with
        # the host's bin suffixed onto PATH for that process alone
        # (`makeCWrapper ... --suffix PATH`, readable in the wrapper binary).
        # So the host stays scoped to the engine instead of entering the
        # interactive PATH, and the two versions cannot drift apart across a
        # lock update.
        #
        # Every run still prints "using pulumi-language-nodejs from $PATH".
        # That is expected on this pin and not a misconfiguration: because the
        # wrapper hands the host over on PATH rather than installing it beside
        # the engine, Pulumi notes where it found it. A verified preview on
        # 2026-08-15 emitted the warning and then ran the program to
        # completion.
        (pulumi.withPackages (ps: [ ps.pulumi-nodejs ]))
        crane
        # The work monorepo's SST deploys drive the Pulumi gcp provider through
        # Application Default Credentials (`gcloud auth application-default
        # login` — one-time browser consent; JSON keys are blocked by org
        # policy, see that repository's ADR-0016). gcloud was a global install before
        # this machine was rebuilt, so nothing restored it and every infra
        # deploy failed with "could not find default credentials". The ADC
        # file itself is auth — application-owned, deliberately not declared.
        google-cloud-sdk
        # The remaining deploy-path CLIs the 2026-08 machine rebuild lost, all
        # found the same way — an sst deploy failing one tool at a time
        # (2026-08-14, during the work monorepo's #4116 deploy):
        #   oci         — the OKE kubeconfig authenticates through an exec
        #                 plugin that spawns `oci`; without it every OKE
        #                 resource reads as "unreachable cluster".
        #   cloudflared — `cloudflared access tcp` carries the pg-oke tunnel
        #                 the migration step connects through.
        #   talosctl    — Talos cluster administration/debugging.
        oci-cli
        cloudflared
        talosctl
        # The shared infrastructure deploy invokes ansible-playbook locally.
        # Its 2026-09-20 apply failed with command-not-found: the executable
        # had never been declared alongside the other deployment tools.
        python3Packages.ansible-core
        # Same rebuild loss, found the same way but by a GATE rather than a
        # deploy (2026-08-14): the work monorepo's pre-push helm-template-check
        # renders every Helm release with `helm template` before a push. Without
        # the binary it reported four charts as FAIL with "(no helm output)" —
        # a missing tool reading as four broken charts, which is the expensive
        # kind of wrong. The gate only fires on changes under
        # `infra/kubernetes-*.ts`, so it stayed invisible until one landed.
        kubernetes-helm
        # The //#lint:actions gate (the work monorepo's lint-actions.sh) shells
        # out to actionlint; a global install the 2026-08 rebuild lost. Found
        # when the turbo-inputs fix invalidated the long-cached gate and it
        # actually ran (2026-08-14).
        actionlint
        # Same gate family as helm and actionlint, but this one was never
        # declared anywhere at all — not nixpkgs, not Homebrew, not npm — and
        # it fails OPEN, which is why it went unnoticed. Lefthook runs the
        # commit-msg and pre-push guards in the property-data repository, and
        # the shims it writes into `.git/hooks/` walk a list of fallbacks
        # (`lefthook -h`, an npx cache path, node_modules, mise, uv, devbox)
        # and, when every one misses, print "Can't find lefthook in PATH" and
        # exit 0. Measured 2026-08-15: that clone's commit-msg hook returned 0
        # on a message that violates the conventional-commit rule it enforces,
        # so the guards had been passing by never running. A missing tool
        # reading as a green gate is worse than one reading as a red gate.
        lefthook
        # The minimal build retains the GDAL/OGR command suite plus VRT, WebP,
        # SQLite/MBTiles, and projection support without unrelated cloud drivers.
        gdalMinimal
        pmtiles
      ])
      ++ [
        inputs.llm-agents.packages.${system}.herdr
        # Outside the `with pkgs;` list so the name unambiguously means the
        # let-bound override above, not pkgs.gcx.
        gcx
      ]
      # The launcher execs a macOS app bundle, so it exists only on darwin.
      ++ lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ codex ];

    programs.zsh.initContent = lib.mkAfter ''
      eval "$(${lib.getExe pkgs.mise} activate zsh)"
    '';

    # Non-interactive shells — an agent's Bash tool, Codex, a hook — never run
    # the prompt hook `mise activate` installs, so a tool only mise provides
    # (on 2026-10-06, a project pinning an OpenTelemetry code generator for its
    # gate) was "not found" there while interactive shells had it. mise's
    # shims resolve each project's pins by working directory without a hook.
    #
    # APPENDED, unlike `mise activate --shims` (which prepends): the shims
    # directory also holds python, python3 and node, and in front they would
    # shadow the Nix-provided launchers. Last on PATH, they only answer for
    # names nothing earlier provides. ~/.zshenv runs for every zsh, so this
    # also lands in interactive shells, where `mise activate` above manages
    # PATH itself.
    programs.zsh.envExtra = ''
      if [[ ":$PATH:" != *":${config.xdg.dataHome}/mise/shims:"* ]]; then
        path+=("${config.xdg.dataHome}/mise/shims")
      fi
    '';

    # This is a public fallback policy, not a project lock. Exact project runtime
    # versions belong in each project's repository.
    #
    # `trusted_config_paths = ["/"]` trusts every project's mise.toml without a
    # per-repository `mise trust` (owner's decision, 2026-10-06). Untrusted
    # configs made mise refuse to run at all in a fresh checkout on a new Mac.
    #
    # `disable_tools = ["python"]`: uv is the only owner of Python. Without it,
    # trusting every config let a project's `python = "3.12"` in mise.toml
    # install a second interpreter (2026-10-06), so the same repository ran
    # mise's 3.12 in an interactive shell — where `mise activate` puts it ahead
    # of the uv launcher — and uv's 3.14 in an agent's shell. mise now ignores
    # a project's python pin (measured with MISE_DISABLE_TOOLS=python: it drops
    # out of `mise ls --current`); a project pins Python in `.python-version`,
    # which the uv launcher reads.
    xdg.configFile."mise/config.toml".text = ''
      [tools]
      node = "24"

      [settings]
      trusted_config_paths = ["/"]
      disable_tools = ["python"]
    '';

    # Codex computer use: allow the targets it otherwise refuses, so it stops
    # asking the owner for permission every time (owner request 2026-10-05).
    # Equivalent to `defaults write -g ComputerUseAllowForbiddenTargets -bool YES`.
    targets.darwin.defaults.NSGlobalDomain.ComputerUseAllowForbiddenTargets = true;
  };
}
