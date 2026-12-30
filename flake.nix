{
  description = "Public multi-host Nix configuration for macOS and future NixOS servers";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";

    nix-darwin = {
      url = "github:nix-darwin/nix-darwin/nix-darwin-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Packages for AI coding agents, updated daily by upstream automation:
    # Herdr and ccstatusline come from here. Claude Code no longer does — it
    # updates itself; see modules/home/development.nix.
    #
    # Its nixpkgs is deliberately NOT followed to ours. This input pins
    # nixpkgs-unstable, and overriding that would rebuild every derivation away
    # from what upstream tests and publishes to its own binary cache, for no
    # benefit — the package is a signed vendor binary plus a wrapper.
    llm-agents.url = "github:numtide/llm-agents.nix";

    # kache, the Rust compiler cache (modules/home/caches.nix): upstream's own
    # signed Mac download. Building it took a new Mac over 10 minutes and 406 of
    # its 724 builds (travel Mac, 2026-12-22). On that day the public Nix cache
    # had 2.5.0, without 2.5.1's fix for locking in a shared store.
    # `./scripts/update.sh` moves the version.
    kache = {
      url = "https://github.com/kunobi-ninja/kache/releases/download/v2.5.1/kache-aarch64-apple-darwin.tar.gz";
      flake = false;
    };

    # Matt Pocock's engineering skills. Consumed as a pinned source tree rather
    # than installed with `claude plugins install`, which writes mutable state
    # this repository could not restore. MIT licensed, so nothing is vendored:
    # only referenced, and updated with `./scripts/update.sh mattpocock-skills`.
    mattpocock-skills = {
      url = "github:mattpocock/skills";
      flake = false;
    };

    # Anthropic's own example skills. Upstream ships a marketplace but no
    # plugin manifest at the root, so it cannot be loaded as one plugin the way
    # mattpocock-skills is; modules/home/ai selects individual skill
    # directories from it for Claude Code instead — what `npx skills add`
    # does, minus the mutable copy under ~/.claude. Apache-2.0, referenced not
    # vendored, and updated with `./scripts/update.sh anthropic-skills`.
    anthropic-skills = {
      url = "github:anthropics/skills";
      flake = false;
    };

    # Lauren Tan's pstack playbooks, read on demand from the generated
    # Claude Code tree. Pin the revision so a routine flake update cannot
    # change reviewed instructions. MIT licensed, referenced without
    # vendoring. Update with `nixup pstack` and review the diff.
    pstack-src = {
      url = "github:cursor/plugins/aa9d1dfec8a1e0a24e6cd71fb4f85d8ce66e75cb";
      flake = false;
    };

    # pmwoz's T3 Code port of the same playbooks, read under T3 instead of the
    # tree above. Its pins.json must name pstack-src's revision; ai/pstack
    # checks every undeclared file against those upstream bytes. MIT
    # licensed, referenced without vendoring. Update with `nixup t3-pstack`.
    t3-pstack-src = {
      url = "github:pmwoz/t3-pstack/37c1318593204a8fbb2db0c62cae83a7a16e5326";
      flake = false;
    };

    # Reviewed prose only; tstackCommands links its modes as commands. No upstream watcher.
    tstack-src = {
      url = "github:t3dotgg/tstack/b4260d887cf22bd26617cdf86847138577d46414";
      flake = false;
    };

    # Paul Bakaus's Impeccable design skill, which grew out of Anthropic's
    # frontend-design. Upstream installs it with `npx skills add` or its
    # plugin marketplace, both of which write a mutable copy under ~/.claude;
    # modules/home/ai builds the skill directory from this pinned tree
    # instead. Apache-2.0, referenced not vendored, and updated with
    # `./scripts/update.sh impeccable`.
    impeccable = {
      url = "github:pbakaus/impeccable";
      flake = false;
    };

    no-slop-design = {
      url = "github:agshinrajabov/no-slop-design";
      flake = false;
    };
    ui-ux-pro-max = {
      url = "github:nextlevelbuilder/ui-ux-pro-max-skill";
      flake = false;
    };

    # Alchemy, pinned to the release tag of the @alchemy.run/domain version the
    # projects install, for the alchemy-domain skill that package ships
    # (packages/domain/skills/alchemy-domain). The tag, not main: the skill
    # changes with the Domain API between releases, so a main-tracking one would
    # teach calls the installed package does not have. `./scripts/update.sh`
    # excludes this input from its release-tag moves, because upstream's
    # latest release is not necessarily the one the projects install: move
    # this tag by hand when the projects move to a new Alchemy release.
    # Apache-2.0, referenced not vendored.
    alchemy-src = {
      url = "github:alchemy-run/alchemy/v2.0.0-beta.88";
      flake = false;
    };

    # iOS and App Store skills, for every native Apple project on this Mac
    # (modules/home/ai selects the directories). All MIT, referenced not
    # vendored, and moved by `nix flake update`.
    #
    # asc-skills teaches the `asc` App Store Connect CLI that homebrew.nix
    # installs. Its commits follow asc releases ("sync skills with asc X"), so
    # when Homebrew moves asc, update this input in the same change; a skill
    # written for a newer or older asc teaches commands the binary lacks.
    asc-skills = {
      url = "github:rorkai/app-store-connect-cli-skills";
      flake = false;
    };
    # Rejection-pattern preflight against the App Review Guidelines; its
    # SKILL.md records which guideline revision it is synced to.
    app-store-preflight-skills = {
      url = "github:truongduy2611/app-store-preflight-skills";
      flake = false;
    };
    # Paul Hudson's Swift skills, one repository each.
    swiftui-skill = {
      url = "github:twostraws/SwiftUI-Agent-Skill";
      flake = false;
    };
    swift-concurrency-skill = {
      url = "github:twostraws/Swift-Concurrency-Agent-Skill";
      flake = false;
    };
    swift-testing-skill = {
      url = "github:twostraws/Swift-Testing-Agent-Skill";
      flake = false;
    };

    # Grafana's gcx CLI, pinned to a release tag. It serves two consumers:
    # modules/home/development.nix downloads that release's program, and
    # modules/home/ai loads the repository's claude-plugin/ directory as a
    # Claude Code plugin. Taking both from the same tag keeps the binary and
    # the skills that describe it at one version by construction.
    #
    # A tag pin does not advance with `nix flake update`, so
    # `./scripts/update.sh` moves it: on a full run, or `update.sh gcx`, it
    # rewrites this tag to the latest GitHub release, re-locks, and writes the
    # download's hash to modules/home/gcx-pin.json. It is a tag rather than the
    # default branch because gcx's version is derived from it.
    gcx-src = {
      url = "github:grafana/gcx/v1.12.0";
      flake = false;
    };

    # The DivMode Homebrew tap, which carries BareDeck, the Stream Deck app
    # (modules/darwin/homebrew.nix). Its cask follows BareDeck's releases;
    # `nixup baredeck` moves this pin, and activation upgrades the app to it.
    homebrew-divmode-tap = {
      url = "github:DivMode/homebrew-tap";
      flake = false;
    };

    # Claude Code plugin that dispatches scoped work to the Codex CLI and keeps
    # each execution's prompt, raw events, and handoff. Pinned to the v0.5.1
    # tag (a pre-release on upstream's release/0.5.1 branch, never merged to
    # main): it adds the background runner the skills launch Codex through,
    # which v0.5.0 lacks. modules/home/ai loads it as a plugin and layers the
    # local delegation policy onto it. MIT; referenced, not vendored. A tag
    # pin does not move with `nix flake update`; edit the tag to upgrade.
    codex-orchestrator = {
      url = "github:alexzh3/codex-orchestrator/v0.6.0";
      flake = false;
    };

    # Claude Code plugin that forwards tasks to the local Antigravity CLI
    # (`agy -p`) and returns its output. Upstream installs it through its
    # marketplace, which writes mutable state under ~/.claude; modules/home/ai
    # loads its plugins/agy directory from this pinned tree instead. MIT;
    # referenced, not vendored. A tag pin does not move with
    # `nix flake update`; edit the tag to upgrade.
    antigravity-plugin-cc = {
      url = "github:simplybychris/antigravity-plugin-cc/v0.5.0";
      flake = false;
    };

    nix-homebrew.url = "github:zhaofengli/nix-homebrew";

    homebrew-core = {
      url = "github:homebrew/homebrew-core";
      flake = false;
    };

    homebrew-cask = {
      url = "github:homebrew/homebrew-cask";
      flake = false;
    };

    # The memory brake (modules/darwin/membrake.nix): our own public
    # repository, moved by `nix flake update`. It builds with this flake's
    # nixpkgs so there is one nixpkgs in the closure.
    membrake = {
      url = "github:DivMode/membrake";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    inputs@{
      nixpkgs,
      nix-darwin,
      ...
    }:
    let
      localPath = builtins.getEnv "NIX_CONFIG_LOCAL";
      rawLocal =
        if localPath == "" then
          import ./local.example.nix
        else if builtins.substring 0 1 localPath != "/" then
          throw "NIX_CONFIG_LOCAL must be an absolute path"
        else
          import (builtins.toPath localPath);
      requiredLocalFields = [
        "user"
        "system"
        "homeDirectory"
        "git"
        "onePassword"
        "downloadsDirectory"
      ];
      missingLocalFields = builtins.filter (name: !(builtins.hasAttr name rawLocal)) requiredLocalFields;
      gitFieldsPresent =
        rawLocal ? git
        && builtins.isAttrs rawLocal.git
        && builtins.all (name: builtins.hasAttr name rawLocal.git) [
          "name"
          "email"
          "signingKey"
          "signingKeyReference"
        ];
      local =
        if missingLocalFields != [ ] then
          throw "local.nix is missing one or more required top-level fields; compare it with local.example.nix"
        else if !gitFieldsPresent then
          throw "local.nix git must define name, email, signingKey, and signingKeyReference; preserve existing fields and add the signing key reference from local.example.nix"
        else if
          !(builtins.all (value: builtins.isString value && value != "") [
            rawLocal.user
            rawLocal.system
            rawLocal.homeDirectory
            rawLocal.git.name
            rawLocal.git.email
            rawLocal.git.signingKey
            rawLocal.git.signingKeyReference
          ])
        then
          throw "local.nix identity values must be non-empty strings"
        else if builtins.match "^/Users/[^/]+$" rawLocal.homeDirectory == null then
          throw "local.nix homeDirectory must be an absolute /Users/<name> path"
        else if
          !(builtins.isString rawLocal.downloadsDirectory)
          || builtins.match "^/.+[^/]$" rawLocal.downloadsDirectory == null
        then
          throw "local.nix downloadsDirectory must be an absolute path with no trailing slash; Chrome's DownloadDirectory policy has no fallback, so it must also name a location that is always present"
        else if rawLocal.system != "aarch64-darwin" then
          throw "local.nix system must be aarch64-darwin"
        else if builtins.match "^[^[:space:]@]+@[^[:space:]@]+$" rawLocal.git.email == null then
          throw "local.nix git.email must be a valid non-empty commit email"
        else if builtins.match "^ssh-ed25519 [A-Za-z0-9+/=]+( .*)?$" rawLocal.git.signingKey == null then
          throw "local.nix git.signingKey must be an Ed25519 SSH public key, never private-key material"
        else
          rawLocal;
      localConfigured = localPath != "";
      identity = import ./lib/host-identity.nix;
      mkDarwin =
        host: settings:
        let
          # The travel Mac leaves the network its file server is on, and Chrome's
          # DownloadDirectory has no fallback, so its downloads stay on its own disk.
          local =
            identity.check host settings
            // nixpkgs.lib.optionalAttrs (host == "travel-mac") {
              downloadsDirectory = "${settings.homeDirectory}/Downloads";
            };
        in
        builtins.seq local (
          nix-darwin.lib.darwinSystem {
            inherit (local) system;
            specialArgs = {
              unattended = builtins.getEnv "NIX_CONFIG_UNATTENDED" == "1";
              inherit
                inputs
                local
                localConfigured
                ai
                host
                ;
            };
            modules = [ ./hosts/mac.nix ];
          }
        );
      exampleStudio = mkDarwin "example-mac" (import ./local.example.nix);
      ai = import ./ai;
      agentHooks =
        system:
        import ai.hooks {
          pkgs = nixpkgs.legacyPackages.${system};
          statusLine =
            (import ./modules/home/ai/ccstatusline.nix {
              inherit inputs;
              inherit (nixpkgs) lib;
              pkgs = nixpkgs.legacyPackages.${system};
            }).statusLine;
        };
    in
    {
      darwinConfigurations = {
        example-mac = mkDarwin "example-mac" local;
        # Only adapt the public template. A supplied file must match as written.
        travel-mac = mkDarwin "travel-mac" (if localConfigured then local else identity.forTravel local);
      };

      packages.aarch64-darwin =
        import ./bootstrap {
          pkgs = nixpkgs.legacyPackages.aarch64-darwin;
          inherit local;
        }
        // {
          # For a new Mac's first switch (scripts/setup-mac.sh).
          inherit (inputs.nix-darwin.packages.aarch64-darwin) darwin-rebuild;
          # For the binary cache (.github/workflows/nix-cache.yml): a file that names
          # every output, so that all of them are in its closure.
          programs =
            let
              pkgs = nixpkgs.legacyPackages.aarch64-darwin;
              outputs = program: map (output: program.${output}) program.outputs;
            in
            pkgs.writeText "programs" (
              toString (
                builtins.concatMap outputs (
                  builtins.attrValues (import ./lib/programs.nix { inherit inputs pkgs; })
                )
              )
            );
        };

      checks =
        nixpkgs.lib.genAttrs
          [
            "aarch64-darwin"
            "aarch64-linux"
            "x86_64-linux"
          ]
          (system: {
            inherit ((agentHooks system).tests)
              agent-hooks
              agent-hooks-reject-exit
              agent-hooks-reject-stop
              agent-hooks-reject-stop-kind
              agent-hooks-goal
              agent-hooks-supervisor
              ;
            pstack-contract =
              (import ai.pstack {
                inherit inputs;
                pkgs = nixpkgs.legacyPackages.${system};
              }).tree;
            t3-pstack-contract =
              (import ai.pstack {
                inherit inputs;
                pkgs = nixpkgs.legacyPackages.${system};
              }).t3Tree;
            t3-references =
              (import ai.pstack {
                inherit inputs;
                pkgs = nixpkgs.legacyPackages.${system};
              }).references;
            heredoc-safe-bash =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                shell = import ./lib/shell.nix { inherit pkgs; };
                checkPipe = shell.writeShellScript "check-heredoc-pipe" ''
                  # A here-string appends one newline to the payload.
                  printf -v short '%0511d' 0
                  if ! [ -p /dev/stdin ] <<< "$short"; then
                    echo '512-byte here-string should use a pipe' >&2
                    exit 1
                  fi
                  # -f, not ! -p: a redirection that fails must not pass.
                  if ! [ -f /dev/stdin ] <<< "''${short}0"; then
                    echo '513-byte here-string should use a file' >&2
                    exit 1
                  fi
                  printf '%s\n' '512 bytes: pipe' '513 bytes: file'
                '';
                # nix-darwin and Home Manager generate their activation scripts
                # with nixpkgs' Bash, so activation text uses no here-document:
                # a payload over 512 bytes could block on its own pipe there.
                hostConfig = inputs.self.darwinConfigurations.${local.host or "example-mac"}.config;
                activationText = pkgs.writeText "activation-text" (
                  builtins.unsafeDiscardStringContext (
                    pkgs.lib.concatStringsSep "\n" (
                      pkgs.lib.mapAttrsToList (_: script: script.text or script) hostConfig.system.activationScripts
                      ++ pkgs.lib.concatMap (user: map (entry: entry.data) (pkgs.lib.attrValues user.home.activation)) (
                        pkgs.lib.attrValues hostConfig.home-manager.users
                      )
                    )
                  )
                );
              in
              pkgs.runCommand "heredoc-safe-bash" { } ''
                cd ${./.}
                grep -rnE --include='*.nix' '\bpkgs\.(writeShellApplication|writeShellScript(Bin)?|runtimeShell|bash(NonInteractive|Interactive)?)\b' . > "$TMPDIR/shell-uses" \
                  || [ "$?" -eq 1 ]
                grep -vE '^\./lib/shell\.nix:' \
                  "$TMPDIR/shell-uses" > "$TMPDIR/runtime-shell-uses" || [ "$?" -eq 1 ]
                if [ -s "$TMPDIR/runtime-shell-uses" ]; then
                  cat "$TMPDIR/runtime-shell-uses" >&2
                  echo 'Use lib/shell.nix so runtime Bash cannot block on its own here-document pipe.' >&2
                  exit 1
                fi
                # nix-darwin's own macOS version check feeds two version
                # numbers of a few bytes each, under 512.
                grep -nE '^[^#]*<<' ${activationText} \
                  | grep -vF \
                    -e 'read -ra osVersion <<<"$(sw_vers -productVersion)"' \
                    -e 'read -r minMajor minMinor _ <<<14.0' \
                  > "$TMPDIR/activation-heredocs" || [ "$?" -eq 1 ]
                if [ -s "$TMPDIR/activation-heredocs" ]; then
                  cat "$TMPDIR/activation-heredocs" >&2
                  echo 'Activation runs under nixpkgs Bash: feed it with < <(printf ...) or a [[ ]] match instead.' >&2
                  exit 1
                fi
                ${checkPipe} > "$out"
              '';
            host-identity =
              let
                studio = import ./local.example.nix;
                travel = identity.forTravel studio;
                accepts = host: settings: (builtins.tryEval (mkDarwin host settings)).success;
              in
              assert accepts "example-mac" studio;
              assert accepts "travel-mac" travel;
              assert accepts "travel-mac" (travel // { laptop = true; });
              assert
                !accepts "travel-mac" (
                  travel
                  // {
                    laptop = true;
                    homeVpn = { };
                  }
                );
              assert !accepts "travel-mac" (travel // { host = "example-mac"; });
              assert !accepts "travel-mac" (travel // { githubRunners = { }; });
              nixpkgs.legacyPackages.${system}.writeText "host-identity" "Host identity checks passed\n";
            # Evaluate the two launchd job sets without building a Darwin system.
            travel-mac =
              let
                travel = if (local.host or "example-mac") == "travel-mac" then local else identity.forTravel local;
                # Travel setup can inherit an armed handoff from the Studio. The tunnel
                # home is only in the Mac's own local.nix, so CI needs a stand-in.
                checked = nixpkgs.lib.recursiveUpdate travel {
                  laptop = false; # Exercise the mini even when running checks on a MacBook.
                  t3Code.serviceHandoff.id = "check";
                  homeVpn = {
                    router = "home.example.com:51820";
                    routerPublicKey = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
                    keyReference = "op://ExampleVault/ffffffffffffffffffffffffff/credential";
                    address = "192.0.2.10";
                    addresses = [ "198.51.100.66" ];
                  };
                };
                inherit (mkDarwin "travel-mac" checked) config;
                jobs =
                  builtins.attrNames config.launchd.daemons
                  ++ builtins.attrNames config.home-manager.users.${local.user}.launchd.agents;
                studioJob = name: builtins.match "(github-runner|ci-runner|release-socket)-.*" name != null;
                host = config.environment.etc."nix-config/host".text;
                # Every plist nix-darwin installs, including one declared as a file.
                # modules/darwin/job-names.nix makes the build fail for a Home
                # Manager agent it can't name.
                named =
                  file: nixpkgs.lib.hasInfix "<string>${(import ./lib/launchd.nix).launchers}/" (toString file.text);
                unnamed = map (file: file.target) (
                  builtins.filter (file: file.enable && !(named file)) (
                    nixpkgs.lib.concatMap builtins.attrValues [
                      config.environment.launchDaemons
                      config.environment.launchAgents
                      config.environment.userLaunchAgents
                    ]
                  )
                );
              in
              if builtins.any studioJob jobs then
                throw "travel-mac must not run the Studio's CI or release jobs"
              else if !(builtins.elem "home-vpn" jobs && builtins.elem "home-vpn-key" jobs) then
                throw "travel-mac must start its tunnel home"
              else if builtins.elem "t3-service-handoff" jobs then
                throw "travel-mac must not install a T3 server"
              else if config.services.openssh.enable == true then
                throw "travel-mac must not enable Remote Login"
              else if host != "travel-mac\n" then
                throw "travel-mac must select itself on the next rebuild"
              else if unnamed != [ ] then
                throw "macOS would list these travel-mac jobs under their program's name, such as sh: ${toString unnamed}"
              else
                nixpkgs.legacyPackages.${system}.writeText "travel-mac" host;
            ${if nixpkgs.lib.hasSuffix "-darwin" system then "apple-business" else null} =
              import ./modules/darwin/apple-business/check.nix
                {
                  pkgs = nixpkgs.legacyPackages.${system};
                  inherit mkDarwin identity;
                };
            github-runner-slot-plists =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                inherit (pkgs) lib;
                # Exercise the example slots even during an impure check on a host without runners.
                daemons = exampleStudio.config.environment.launchDaemons;
                slots = builtins.attrNames (
                  lib.filterAttrs (name: _: lib.hasPrefix "org.nixos.github-runner-mac-" name) daemons
                );
                storeReferences = builtins.filter (
                  name:
                  let
                    inherit (daemons.${name}) text;
                  in
                  builtins.hasContext text || lib.hasInfix "/nix/store" text
                ) slots;
              in
              if slots == [ ] then
                throw "example-mac generated no GitHub runner slot plists"
              else if storeReferences != [ ] then
                throw "GitHub runner slot plists reference the Nix store: ${lib.concatStringsSep ", " storeReferences}"
              else
                pkgs.writeText "github-runner-slot-plists" "Checked ${toString (builtins.length slots)} slot plists\n";
            # Which temp directories a session and its shells get on the Studio
            # (modules/home/caches.nix). A wrong answer moves the files of running
            # sessions, or puts browser profiles back on the external volume.
            # scripts/rebuild.sh builds this one before it activates.
            agent-scratch =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                shell = import ./lib/shell.nix { inherit pkgs; };
                df = shell.writeShellScript "df" ''
                  echo header
                  echo "disk 0 0 $FREE"
                '';
                studio = import ./local.example.nix;
                home = exampleStudio.config.home-manager.users.${studio.user};
              in
              # As a session variable it would reach every shell, where TMPDIR
              # follows it and the launcher keeps a value that is already set.
              assert nixpkgs.lib.assertMsg (
                !home.home.sessionVariables ? CLAUDE_CODE_TMPDIR
              ) "The Studio must not declare CLAUDE_CODE_TMPDIR: only the claude launcher sets it.";
              pkgs.runCommand "agent-scratch"
                {
                  launcher = home.nixConfig.agentScratch;
                  vars = "export TMPDIR=\"${home.home.sessionVariables.TMPDIR}\"";
                  passAsFile = [
                    "launcher"
                    "vars"
                  ];
                }
                ''
                  home=$PWD/home external=$PWD/external
                  mkdir -p "$home/.agent-scratch"
                  for part in launcher vars; do
                    file=$part"Path"
                    sed -e "s#${studio.homeDirectory}#$home#g; s#${studio.cacheDirectory}#$external#g" \
                      -e "s#/bin/df#${df}#g; s#/usr/bin/awk#awk#g; s#/run/current-system/sw/bin/volume-watch#\$WATCH#g" "''${!file}" > "$part"
                  done
                  check() {
                    local want=$1 got
                    shift
                    got=$(env -u CLAUDE_CODE_TMPDIR -u AGENT_TMPDIR TMPDIR=/old WATCH=true "$@" bash -euc \
                      '. ./launcher 2> warning; echo "''${CLAUDE_CODE_TMPDIR-unset} $TMPDIR"; . ./vars; echo "$TMPDIR"' | tr '\n' ' ')
                    [[ "$got" == "$want" ]] || { echo "$*: got $got, want $want" >&2; exit 1; }
                  }
                  scratch=$home/.agent-scratch
                  # Each: CLAUDE_CODE_TMPDIR, TMPDIR of Claude Code, TMPDIR of its shells.
                  # Before activation has made the directory, Claude Code keeps its default.
                  check "unset /old $scratch " FREE=900000000
                  touch "$scratch/.nix-config"
                  check "$scratch $scratch $scratch " FREE=900000000
                  # Short of room: only the session's own files move, with a warning,
                  # and only to a volume that answers.
                  check "$external/tmp $scratch $scratch " FREE=1000
                  grep -q 'GiB free' warning
                  check "$scratch $scratch $scratch " FREE=1000 WATCH=false
                  # A session from before this directory keeps the external one.
                  check "$external/tmp /old $external/tmp " FREE=900000000 CLAUDE_CODE_TMPDIR="$external/tmp"
                  touch "$out"
                '';
            # modules/darwin/periodic-jobs.nix refuses scheduled launchd jobs
            # that are not on its allowlist, including raw plists and jobs
            # that share a name with an approved job of another kind.
            no-periodic-jobs =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                inherit (pkgs) lib;
                local = import ./local.example.nix;
                program.ProgramArguments = [ "/usr/bin/true" ];
                poller = program // {
                  StartInterval = 60;
                };
                login = program // {
                  RunAtLoad = true;
                };
                plist = label: job: lib.generators.toPlist { escape = true; } (job // { Label = label; });
                plistSource = label: job: builtins.toFile "${label}.plist" (plist label job);
                example = exampleStudio.extendModules {
                  modules = [
                    {
                      environment.launchDaemons."fixture-disabled.plist" = {
                        enable = false;
                        source = plistSource "fixture-disabled" poller;
                      };
                      environment.launchAgents."fixture-login.plist".source = plistSource "fixture-login" login;
                    }
                  ];
                };
                fixture = example.extendModules {
                  modules = [
                    {
                      launchd.daemons.fixture-poller.serviceConfig = poller;
                      # agy-update is approved only as a user agent and nix-gc only as a daemon.
                      launchd.daemons.agy-update.serviceConfig = poller;
                      launchd.agents.nix-gc.serviceConfig = poller;
                      launchd.user.agents.fixture-user.serviceConfig = poller;
                      environment.launchAgents."fixture-source.plist".source = plistSource "fixture-source" poller;
                      environment.launchDaemons."fixture-override.plist" = {
                        text = plist "fixture-override" login;
                        source = plistSource "fixture-override" poller;
                      };
                      environment.userLaunchAgents."fixture-text.plist".text = plist "fixture-text" poller;
                      home-manager.users.${local.user} = {
                        launchd.agents.fixture-agent = {
                          enable = true;
                          config = program // {
                            StartCalendarInterval = [ { Hour = 3; } ];
                          };
                        };
                        home.file."Library/LaunchAgents/fixture-home.plist".text = plist "fixture-home" poller;
                      };
                    }
                  ];
                };
                refusals =
                  host:
                  map (a: a.message) (
                    builtins.filter (
                      a: !a.assertion && lib.hasPrefix "Periodic launchd jobs are forbidden" a.message
                    ) host.config.assertions
                  );
                caught = refusals fixture;
                missed = builtins.filter (name: !(lib.hasInfix name (toString caught))) [
                  "fixture-poller"
                  "system daemon org.nixos.agy-update"
                  "system agent org.nixos.nix-gc"
                  "fixture-user"
                  "fixture-source"
                  "fixture-override"
                  "fixture-text"
                  "fixture-agent"
                  "fixture-home"
                ];
              in
              if refusals example != [ ] then
                throw "the example host already has an unlisted periodic job: ${toString (refusals example)}"
              else if missed != [ ] then
                throw "periodic jobs not refused: ${toString missed}. Refusals: ${toString caught}"
              else
                pkgs.writeText "no-periodic-jobs" "${builtins.head caught}\n";
            codex-journal =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                journal = import ./ai/codex-orchestrator/codex-journal.nix { inherit pkgs; };
                shell = import ./lib/shell.nix { inherit pkgs; };
              in
              pkgs.runCommand "codex-journal-tests"
                {
                  nativeBuildInputs = [
                    shell.bash
                    pkgs.git
                    pkgs.jq
                    pkgs.python3
                  ];
                }
                ''
                  repo="$TMPDIR/example-repo"
                  git init --initial-branch=example-branch "$repo"
                  git -C "$repo" -c user.name=Example -c user.email=example@example.invalid \
                    commit --allow-empty -m 'Example baseline'
                  if ! bash ${ai.codexOrchestrator.journalTest} \
                    ${pkgs.lib.getExe journal} ${inputs.codex-orchestrator} \
                    "$repo" "$TMPDIR/evidence"; then
                    find "$TMPDIR/evidence" -type f ! -path '*/plugin/*' -print -exec cat {} \;
                    exit 1
                  fi
                  echo 'codex-journal tests passed' > "$out"
                '';
            orchestration-docs = (import ./docs/links.nix { pkgs = nixpkgs.legacyPackages.${system}; }).tests;
            codex-config-merge = (import ./ai/codex { pkgs = nixpkgs.legacyPackages.${system}; }).tests;
            command-governor-settings =
              (import ./modules/home/command-governor-settings.nix {
                pkgs = nixpkgs.legacyPackages.${system};
              }).tests;
            cli-proxy-state =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                python = pkgs.python3.withPackages (p: [
                  p.pyyaml
                ]);
              in
              pkgs.runCommand "cli-proxy-state-tests" { } ''
                cp ${./modules/home/cli-proxy-state.py} cli-proxy-state.py
                cp ${./modules/home/cli-proxy-state-test.py} cli-proxy-state-test.py
                ${python}/bin/python3 cli-proxy-state-test.py
                touch "$out"
              '';
            onepassword-connect =
              let
                pkgs = nixpkgs.legacyPackages.${system};
              in
              pkgs.runCommand "onepassword-connect-tests"
                {
                  # The HTTP fixtures bind and connect only on loopback.
                  __darwinAllowLocalNetworking = pkgs.stdenv.hostPlatform.isDarwin;
                }
                ''
                  mkdir scripts
                  cp ${./scripts/onepassword_connect.py} scripts/onepassword_connect.py
                  cp ${./scripts/onepassword-connect-env.py} scripts/onepassword-connect-env.py
                  cp ${./scripts/onepassword-connect-test.py} scripts/onepassword-connect-test.py
                  cd scripts
                  ${pkgs.python3}/bin/python3 -B onepassword-connect-test.py
                  touch "$out"
                '';
            # The signal guard agent shells load (ai/shell-guard), run in every
            # shell it must work in: Nix's bash and zsh, and the system's own
            # (scripts with a /bin/bash shebang get bash 3.2; both clients run
            # commands in /bin/zsh). macOS only (a null attribute name is
            # omitted): the test starts its processes with the system's
            # /usr/bin/perl and /bin/sleep. The build cannot execute /bin/ps,
            # so the guard's fallback finds this ps on PATH. The test signals
            # only processes it started itself.
            ${if nixpkgs.lib.hasSuffix "-darwin" system then "agent-kill-guard" else null} =
              let
                pkgs = nixpkgs.legacyPackages.${system};
                shell = import ./lib/shell.nix { inherit pkgs; };
              in
              pkgs.runCommand "agent-kill-guard-tests" { nativeBuildInputs = [ pkgs.ps ]; } ''
                names="$(${pkgs.python3}/bin/python3 -c '
                import importlib.util, sys
                spec = importlib.util.spec_from_file_location("nix_only_guard", sys.argv[1])
                guard = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(guard)
                print(" ".join(sorted(guard.SELF_RESTARTING_UI_AGENTS)))
                ' ${./ai/hooks/nix-only-guard.py})"
                # nix-darwin's /etc/zshenv replaces PATH unless this is set,
                # and the zsh runs would then find /bin/ps again.
                export __NIX_DARWIN_SET_ENVIRONMENT_DONE=1
                for shell in ${pkgs.lib.getExe shell.bashInteractive} ${pkgs.zsh}/bin/zsh /bin/bash /bin/zsh; do
                  echo "kill-guard tests in $shell"
                  "$shell" ${ai.shellGuard.killGuardTest} ${ai.shellGuard.killGuard} "$names" \
                    ${nixpkgs.lib.escapeShellArg ai.shellGuard.environment."BASH_FUNC_kill%%"} \
                    ${nixpkgs.lib.escapeShellArg ai.shellGuard.environment."BASH_FUNC_pkill%%"} \
                    ${nixpkgs.lib.escapeShellArg ai.shellGuard.environment."BASH_FUNC_killall%%"}
                done
                ${pkgs.lib.getExe shell.bashInteractive} ${ai.shellGuard.directory}/privileged-test.sh
                touch "$out"
              '';
          });

      # `nixfmt-tree`, not bare `nixfmt`. `nix fmt` invokes the formatter with
      # the paths to format, and passing none makes bare `nixfmt` read stdin —
      # so the documented `nix fmt` workflow silently formatted nothing and
      # exited non-zero with "unexpected end of input". The treefmt wrapper
      # formats the whole tree when invoked with no arguments, which is what
      # AGENTS.md, README.md, and docs/operations/rebuild.md all tell you to do.
      formatter.aarch64-darwin = nixpkgs.legacyPackages.aarch64-darwin.nixfmt-tree;
      formatter.aarch64-linux = nixpkgs.legacyPackages.aarch64-linux.nixfmt-tree;
      formatter.x86_64-linux = nixpkgs.legacyPackages.x86_64-linux.nixfmt-tree;
    };
}
