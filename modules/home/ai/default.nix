{
  ai,
  config,
  inputs,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../../lib/shell.nix { inherit pkgs; };
  gateEvidence = (local.t3Code or { }).gateEvidence or false;
  pstack = import ai.pstack { inherit inputs pkgs; };

  # Theo's tstack modes as commands (`/catch-up`, `/full-send`, ...) for
  # Claude Code and Codex, linked from the reviewed SKILL.md copies in
  # `pstack.references` (babysit-pr without its Python `scripts/pr-wait`;
  # under T3 it watches natively). sol-loop stays out: the binding rules never
  # use Sol. leaving-pr-comments, which five of them name, is prose only and
  # comes from the same pin. Whole-directory links, as `pstack-route` below:
  # Codex lists a symlinked skill directory.
  tstackCommands =
    lib.genAttrs [
      "babysit-pr"
      "catch-up"
      "council"
      "file-pr"
      "full-send"
      "full-stop"
      "modernize"
      "takeover"
    ] (name: "${pstack.references}/tstack/${name}")
    // {
      leaving-pr-comments = "${inputs.tstack-src}/skills/leaving-pr-comments";
    };
  tstackCommandFiles = listToAttrs (
    lib.concatLists (
      lib.mapAttrsToList (name: source: [
        (nameValuePair "${config.programs.claude-code.configDir}/skills/${name}" { inherit source; })
        (nameValuePair ".codex/skills/${name}" { inherit source; })
      ]) tstackCommands
    )
  );
  inherit (lib)
    concatMapStringsSep
    elem
    listToAttrs
    mapAttrs
    mapAttrs'
    mkEnableOption
    mkIf
    nameValuePair
    ;

  # Matt Pocock's skills, from the pinned flake input.
  #
  # Claude Code loads the whole tree as a plugin, which namespaces every skill
  # as `mattpocock:<name>` and so cannot collide with a built-in or with a
  # project's own skills.
  #
  # Codex is given the same skills as plain skill directories instead. Not
  # because Codex lacks plugins — it has them, with `.codex-plugin/plugin.json`
  # manifests, marketplaces, and `[plugins."<name>@<marketplace>"]` entries in
  # ~/.codex/config.toml — but because the two plugin formats are different and
  # this upstream ships only the Claude Code manifest. There is no Codex plugin
  # here to install.
  #
  # What both clients do share is the portable `SKILL.md` layout, so the same
  # input serves both, composed into each client's native form rather than
  # vendored twice.
  mattPocockSkills = inputs.mattpocock-skills;

  # Individual skills selected from Anthropic's example-skills repository, for
  # Claude Code only. There is no plugin manifest at its root to hand to
  # `plugins` — only a marketplace of two bundles — and most of what it ships
  # (docx, pptx, xlsx, slack-gif-creator, …) is not wanted here, where every
  # skill's description is paid for in every session's context. So the wanted
  # directories are named, and each is linked as a plain skill under
  # ~/.claude/skills, exactly as this repository's own skills under ai/skills
  # are. Unprefixed, because nothing namespaces them; a name here must not
  # collide with a skill in ai/skills or a Claude Code built-in.
  #
  # Deliberately not given to Codex: these are written for Claude Code, and
  # the skills that ARE shared between the two clients live in ai/skills.
  anthropicClaudeSkills = listToAttrs (
    map (name: nameValuePair name "${inputs.anthropic-skills}/skills/${name}") [
      "frontend-design"
    ]
  );

  # Alchemy's own alchemy-domain skill, from the release-tag pin (flake.nix
  # alchemy-src), for every project: the owner uses Alchemy everywhere. The
  # same portable SKILL.md tree serves both clients, linked whole so its
  # references/ directory comes with it.
  alchemyDomainSkill = "${inputs.alchemy-src}/packages/domain/skills/alchemy-domain";

  # iOS and App Store skills for both clients (flake.nix asc-skills and its
  # neighbours). Each is a portable SKILL.md tree, linked whole so its
  # references/ come with it.
  #
  # The asc pack is a selection, not all of it: every description is paid for
  # in every session's context, so only the skills an iOS app's build, sign,
  # TestFlight and review cycle uses are linked. Left out: Apple Ads, ASO,
  # analytics, in-app events, localization, macOS notarization, pricing,
  # RevenueCat, subscriptions, and the What's New writer. A selected skill
  # that names an unselected one only loses that pointer. Checked at
  # 7de1ef7c: the selected skills' cross-references stay inside the set
  # (signing-setup and xcode-build to ad-hoc-distribution, release-flow and
  # submission-health to each other) except release-flow's note on
  # multi-item submissions, which names asc-in-app-events.
  #
  # The asc skills suggest `asc auth login`, which keeps the App Store Connect
  # key in the macOS keychain. The machine credential policy overrides that:
  # a project hands asc its key through its own secret loader.
  iosSkills =
    listToAttrs (
      map (name: nameValuePair name "${inputs.asc-skills}/skills/${name}") [
        "asc-cli-usage"
        "asc-workflow"
        "asc-id-resolver"
        "asc-app-create-ui"
        "asc-signing-setup"
        "asc-ad-hoc-distribution"
        "asc-xcode-build"
        "asc-build-lifecycle"
        "asc-testflight-orchestration"
        "asc-crash-triage"
        "asc-metadata-sync"
        "asc-shots-pipeline"
        "asc-screenshot-resize"
        "asc-submission-health"
        "asc-release-flow"
      ]
    )
    // {
      # The repository root is the skill: SKILL.md, references/ and LICENSE.
      app-store-preflight-skills = "${inputs.app-store-preflight-skills}";
      swiftui-pro = "${inputs.swiftui-skill}/swiftui-pro";
      swift-concurrency-pro = "${inputs.swift-concurrency-skill}/swift-concurrency-pro";
      swift-testing-pro = "${inputs.swift-testing-skill}/swift-testing-pro";
    };

  iosCodexSkills = mapAttrs' (
    name: path:
    nameValuePair ".codex/skills/${name}" {
      source = path;
      recursive = true;
    }
  ) iosSkills;

  # Impeccable's Claude Code skill directory, with its engine binary beside
  # it. The skill's scripts/impeccable launcher runs
  # scripts/bin/<os>-<arch>/impeccable when that binary reports the version in
  # scripts/VERSION, and otherwise downloads one into ~/.impeccable on first
  # use. Placing the release binary here, verified against the digest
  # upstream records in scripts/engine-checksums.txt (the same manifest the
  # launcher verifies its own download against), means nothing is fetched at
  # run time and an `update.sh impeccable` moves the binary with the skill.
  impeccableSkill =
    let
      source = "${inputs.impeccable}/.claude/skills/impeccable";
      version = lib.trim (builtins.readFile "${source}/scripts/VERSION");
      platform = pkgs.stdenv.hostPlatform;
      target = "${if platform.isDarwin then "darwin" else "linux"}-${
        if platform.isAarch64 then "arm64" else "x64"
      }";
      asset = "impeccable-${target}";
      manifest = map (line: lib.filter (field: field != "") (lib.splitString " " line)) (
        lib.splitString "\n" (builtins.readFile "${source}/scripts/engine-checksums.txt")
      );
      entry = lib.findFirst (
        fields: lib.length fields == 3 && lib.head fields == version && lib.elemAt fields 1 == asset
      ) (throw "impeccable: engine-checksums.txt has no ${asset} digest for ${version}") manifest;
      engine = pkgs.fetchurl {
        url = "https://github.com/pbakaus/impeccable/releases/download/engine-v${version}/${asset}";
        sha256 = lib.elemAt entry 2;
      };
    in
    pkgs.runCommand "impeccable-skill-${version}" { } ''
      cp -R ${source} $out
      chmod -R u+w $out
      install -Dm755 ${engine} $out/scripts/bin/${target}/impeccable
    '';

  # Grafana's official Claude Code plugin for the gcx CLI — skills for
  # querying dashboards, metrics, logs and alerts, plus a `grafana-debugger`
  # agent. Upstream documents installation through its plugin marketplace
  # (`/plugin marketplace add grafana/gcx`), which writes mutable state under
  # ~/.claude; loaded from the pinned source tree instead, for the same
  # reason as Matt Pocock's skills above.
  #
  # The plugin lives in a subdirectory: the repository root is the Go module
  # that builds the CLI itself. development.nix builds the binary from the
  # SAME input, so the skills and the CLI they drive cannot drift apart
  # across an update.
  #
  # Skills excluded from both clients. Checked 2026-08-16 against the live
  # stack, not guessed: the SLO product has zero definitions, IRM/OnCall has
  # zero schedules and zero integrations, there is no LLM product to
  # instrument with Agent Observability, no Entity Graph workflow, and
  # Grafana resources are managed from the work monorepo's own
  # infrastructure code, not a gcx-scaffolded Go project. Demo and
  # from-scratch-onboarding tours round out the list. Every bundled skill's
  # description is injected into every session's context (~3.8k tokens for
  # all 24 skills, ~2.5k of it these), so an unused skill is paid for on
  # every prompt. A listed name that later vanishes upstream is a harmless
  # no-op; a product adopted later (an SLO defined, OnCall wired up) means
  # deleting its names from this list.
  gcxSkillsExcluded = [
    "agento11y"
    "agento11y-instrument"
    "agento11y-prod-setup"
    "agento11y-test-starter"
    "diagnose-entity-graph"
    "gcx-demo"
    "gcx-observability"
    "generate-resource-stubs"
    "import-dashboards"
    "oncall-triage"
    "scaffold-project"
    "slo-check-status"
    "slo-investigate"
    "slo-manage"
    "slo-optimize"
  ];

  gcxClaudePlugin = pkgs.runCommand "gcx-claude-plugin" { } ''
    cp -r ${inputs.gcx-src}/claude-plugin $out
    chmod -R u+w $out
    ${concatMapStringsSep "\n" (name: "rm -rf $out/skills/${name}") gcxSkillsExcluded}
  '';

  # codex-orchestrator: Claude Code supervises Codex CLI workers through it.
  # Upstream ships only a Claude Code manifest, and its skills drive the Codex
  # CLI rather than run inside it, so Codex gets nothing from this.
  #
  # Upstream's content is unchanged apart from one frontmatter line per skill
  # (see below). Its skills run bare `python3`, and its tools need 3.10+:
  # macOS's /usr/bin/python3 (3.9.6) fails 27 of its 138 tests
  # (`Counter.total`). The uv-backed `python3` launcher in ../development.nix is
  # what that name resolves to.
  #
  # Local additions are the delegation policy (skills/codex-delegate) with its copy of
  # the shared worker brief, its scope check
  # (local/codex-scope), and journal writer
  # (local/codex-journal). The skill
  # reaches all of them through ${CLAUDE_PLUGIN_ROOT}, and they go away with the
  # plugin.
  codexScope = shell.writeShellApplication {
    name = "codex-scope";
    runtimeInputs = [ pkgs.git ];
    text = builtins.readFile ai.codexOrchestrator.scopeCheck;
  };

  codexJournal = import ../../../ai/codex-orchestrator/codex-journal.nix { inherit pkgs; };

  codexOrchestratorPlugin = pkgs.runCommand "codex-orchestrator-claude-plugin" { } ''
    cp -r ${inputs.codex-orchestrator} $out
    chmod -R u+w $out
    # Upstream's own skills stay readable, because codex-delegate cites them, but Claude may not start
    # them on its own. Each launches Codex without the guard hook, with in-repo run records and
    # upstream's "prefer Codex first" rule, so codex-delegate must be the only way in. Found in
    # independent review 2026-10-03.
    for skill in orchestrate workflow report; do
      sed -i '1a disable-model-invocation: true' $out/skills/$skill/SKILL.md
      grep -qx 'disable-model-invocation: true' $out/skills/$skill/SKILL.md
    done
    cp -r ${ai.codexOrchestrator.delegateSkill} $out/skills/codex-delegate
    chmod u+w $out/skills/codex-delegate
    cp ${ai.delegationAssignment} $out/skills/codex-delegate/assignment.md
    install -Dm755 ${lib.getExe codexScope} $out/local/codex-scope
    install -Dm755 ${lib.getExe codexJournal} $out/local/codex-journal
  '';

  agyUpstream = inputs.llm-agents.packages.${pkgs.stdenv.hostPlatform.system}.antigravity-cli;

  # The agy plugin, unchanged, plus the local `neon` skill, which calls the
  # plugin's wrapper through ${CLAUDE_PLUGIN_ROOT} and so has to live inside
  # the plugin tree (the same layering as codex-delegate above).
  agyClaudePlugin = pkgs.runCommand "agy-claude-plugin" { } ''
    cp -r ${inputs.antigravity-plugin-cc}/plugins/agy $out
    chmod -R u+w $out
    cp -r ${ai.antigravity.neonSkill} $out/skills/neon
  '';

  # The same gcx skills for Codex. Upstream's official cross-agent path is
  # `gcx agent skills install --all`, which copies this identical bundle (the
  # binary embeds claude-plugin/skills/, its canonical source) into
  # ~/.agents/skills as mutable un-restorable state — so it is composed from
  # the store instead, exactly like Matt Pocock's skills below.
  #
  # Enumerated by reading the skills directory rather than a manifest, because
  # the gcx plugin manifest does not list its skills; a skill added or removed
  # upstream is picked up by moving the tag pin alone. Prefixed to mirror the
  # `gcx:` namespacing Claude Code gets for free from the plugin.
  gcxCodexSkills =
    mapAttrs'
      (
        name: _type:
        nameValuePair ".codex/skills/gcx-${name}" {
          source = "${inputs.gcx-src}/claude-plugin/skills/${name}";
          recursive = true;
        }
      )
      (
        lib.filterAttrs (name: type: type == "directory" && !(elem name gcxSkillsExcluded)) (
          builtins.readDir "${inputs.gcx-src}/claude-plugin/skills"
        )
      );

  # Status line packages, segment layout, and the two helper scripts.
  ccstatusline = import ./ccstatusline.nix { inherit inputs lib pkgs; };

  # The plugin manifest is the authoritative list; deriving it here means a
  # skill added or removed upstream is picked up by a lock update alone.
  mattPocockManifest = builtins.fromJSON (
    builtins.readFile "${mattPocockSkills}/.claude-plugin/plugin.json"
  );

  # Prefixed for Codex to mirror the namespacing Claude Code gets for free from
  # the plugin. Without it, upstream's `research` would land on the same path as
  # this repository's own `research` agent.
  mattPocockCodexSkills = listToAttrs (
    map (
      relativePath:
      let
        path = lib.removePrefix "./" relativePath;
        skillName = baseNameOf path;
      in
      nameValuePair ".codex/skills/mattpocock-${skillName}" {
        source = "${mattPocockSkills}/${path}";
        recursive = true;
      }
    ) mattPocockManifest.skills
  );

  codexSkill =
    name: agent:
    pkgs.writeText "codex-skill-${name}.md" ''
      ---
      name: ${name}
      description: ${agent.description}
      ---

      ${builtins.readFile agent.prompt}
    '';

  # Rendered as text rather than a store path, because the upstream
  # `programs.claude-code.agents` option takes either and text keeps the whole
  # agent visible in a single generated file.
  claudeAgentText = name: agent: ''
    ---
    name: ${name}
    description: ${agent.description}
    ---

    ${builtins.readFile agent.prompt}
  '';

  codexServers = mapAttrs (
    _name: server:
    {
      inherit (server) url;
    }
    // lib.optionalAttrs (server ? bearerTokenEnvVar) {
      bearer_token_env_var = server.bearerTokenEnvVar;
    }
  ) ai.mcpServers;

  codexToml = (pkgs.formats.toml { }).generate "codex-config.toml" {
    mcp_servers = codexServers;
  };

  # Codex owns config.toml as mutable application state. This packages the
  # comment-preserving merger and the narrow preference document it overlays;
  # the live file remains a normal writable file rather than a store symlink.
  codexConfig = import ../../../ai/codex { inherit pkgs; };

  # The single global instruction document, composed from the tracked sources
  # under ai/instructions and given VERBATIM to every client below (to agy split
  # in two). One string, several destinations — and the assertions further
  # down hold the consumers to that, to each other and to this exact value,
  # because "by construction" is only true while nobody edits either line.
  #
  # A string, not a store path, and deliberately: `programs.claude-code.context`
  # is typed `either lines path` and branches on `lib.isPath`, which is false
  # for a derivation, so handing it one takes the `.text` branch and fails
  # there against `home.file.<name>.text`'s `nullOr lines` type. A hard
  # evaluation error, measured — see ai/instructions/default.nix.
  instructions = import ai.instructions { inherit pkgs; };
  # The names of agy's parts of that document, in order (ai/instructions):
  # `programs.antigravity-cli.context` writes each to ~/.gemini/<name>.md.
  agyRuleNames = [
    "AGENTS"
    "GEMINI"
  ];

  mcpRegistryJson = pkgs.writeText "ai-mcp-registry.json" (
    builtins.toJSON {
      schemaVersion = 1;
      servers = ai.mcpServers;
    }
  );

  codexSkillFiles = mapAttrs' (
    name: agent:
    nameValuePair ".codex/skills/${name}/SKILL.md" {
      source = codexSkill name agent;
    }
  ) ai.agents;

  # This repository's own shared skills, in Codex's layout. Claude Code gets
  # the same directories through `programs.claude-code.skills` below, which
  # takes a directory path and links the whole tree.
  #
  # `recursive` matters: without it Home Manager symlinks the directory itself,
  # and a client that resolves a skill's supporting files relative to a real
  # directory sees a store path instead. Linking the entries individually keeps
  # the tree shaped the way each client expects.
  #
  # pstack is the exception: one directory link at `pstack-route`. Codex
  # 0.177.1 leaves out of its skill list any skill whose SKILL.md is a
  # symlink, but lists a symlinked skill directory under its frontmatter name
  # (offline `codex debug prompt-input` probe, 2026-12-12). The new path keeps
  # Home Manager from meeting the old real `pstack` directory: it retires that
  # generation's SKILL.md link and its emptied directory on its own, and a
  # rollback reverses both without a collision. The route needs no supporting
  # files beside it; it names the pinned tree by absolute path.
  sharedCodexSkills = mapAttrs' (
    name: path:
    if name == "pstack" then
      nameValuePair ".codex/skills/pstack-route" {
        source = path;
        recursive = false;
      }
    else
      nameValuePair ".codex/skills/${name}" {
        source = path;
        recursive = true;
      }
  ) ai.skills;

  # Claude Code's user-scoped settings. This is desired configuration, so it is
  # declared here rather than left as whatever the client last wrote — the whole
  # point being that an agent, or anything else, can delete ~/.claude and
  # `darwin-rebuild switch` puts it back.
  #
  # Deliberately NOT `programs.claude-code.settings`, which is the one part of
  # that module this configuration does not use. It writes settings.json as a
  # read-only Nix store symlink, and Claude Code writes to that file itself when
  # settings change through its own interface. Pointing an application's
  # writable configuration file at the store is the failure this repository has
  # already paid for once — see the comment at the top of ../mouse.nix — so the
  # file is installed real and reasserted instead, exactly as karabiner.nix and
  # mouse.nix do for applications that own their configuration at runtime.
  #
  # Values changed at runtime are reverted at the next activation. Keys the
  # client writes that Nix does not declare are kept; see installClaudeSettings.
  claudeSettings = {
    skipDangerousModePermissionPrompt = true;
    theme = "dark";
    tui = "fullscreen";

    # No agent command may ever raise a 1Password Touch ID prompt. The guard
    # blocks a typed 1Password CLI call, but not one buried in a script: a stale
    # justfile's top-level backticks ran it on every `just` invocation and
    # prompted the owner five times in one session (2026-10-31). With app
    # integration off, such a call fails instead of asking the desktop app;
    # agents reach 1Password only through Connect.
    #
    # And no agent shell may signal a process group it did not start: the
    # marker and BASH_ENV load the signal guard (../../../ai/shell-guard) into
    # every bash Claude Code starts; the zsh half is `programs.zsh.envExtra`
    # below. On 2026-11-11 a script three levels below a tool call signalled
    # every process group on this Mac (issue #270).
    #
    # The Bash tool runs in Home Manager's zsh, not /bin/zsh: Apple's zsh
    # drops every environment variable whose name is not an identifier from
    # what it hands its children (measured 2026-11-12; Nix's zsh 5.9 passes
    # them), and the guard's loaders for `sh` are such variables
    # (`BASH_FUNC_kill%%`, ../../../ai/default.nix). Both read the same
    # ZDOTDIR configuration.
    env = {
      OP_BIOMETRIC_UNLOCK_ENABLED = "false";
      # The profile's link, not a store path: it outlives a garbage
      # collection under a long-running session.
      CLAUDE_CODE_SHELL = "${config.home.profileDirectory}/bin/zsh";
    }
    // ai.shellGuard.environment;

    # Claude Code keeps itself current: `claude` is Anthropic's native install
    # behind the launcher in ../development.nix, and its background updater
    # follows this channel. "latest" rather than "stable" (about a week
    # behind), because staying on Anthropic's newest release is the reason the
    # binary left Nix. The installer writes this same value on a fresh machine;
    # declaring it means a rebuild puts it back if anything changes it.
    autoUpdatesChannel = "latest";

    # Reasoning effort per model. The key shape is Claude Code's own, read from
    # what the client wrote into the live settings.json rather than guessed:
    # `modelSettings.<modelId>.effortLevel`, with "claude-opus-5" already
    # carrying "high" there before this was declared.
    #
    # Declared so the setting survives, which it otherwise does not: the value
    # was client-written and unowned, so anything that reset it would go
    # unnoticed — the same failure ../../ai/codex/default.nix documents for
    # Codex's model_reasoning_effort.
    #
    # The top-level `model` key is deliberately NOT declared. That is a
    # per-session choice the user makes through /model, and owning it here would
    # revert their pick at every rebuild.
    modelSettings = {
      "claude-fable-5-1".effortLevel = "high";
      "claude-opus-5".effortLevel = "high";
    };

    # Every session starts with permission prompts off. The nix-only-guard
    # managed PreToolUse hook still runs and still denies under this mode, so the
    # machine boundary is unaffected; what bypassing removes is the prompts.
    # It does not protect against prompt injection — the guard does.
    permissions.defaultMode = "bypassPermissions";

    # The owner never answers approval prompts, and T3 Code starts a thread in
    # the permission mode its launcher picked, which overrides defaultMode
    # (2026-12-14: an MCP launch in auto-accept-edits showed a card for
    # `claude-goal status`). Allow rules are checked before Claude Code asks
    # anyone, so a call to a listed tool or server sends T3 no request.
    # Measured with `claude -p --permission-mode acceptEdits`: without the
    # `Bash` rule the debug log shows a PermissionRequest for
    # `claude-goal status`, with it none. Allow rules must name each MCP
    # server: Claude Code 2.1.339 skips `mcp__*` with "Wildcard tool name is
    # not supported in allow rules" and prints that notice in every session.
    # The servers are this repository's own (ai.mcpServers), T3 Code's, the
    # claude.ai ones T3's Claude threads load, and one per local.nix project,
    # because a project's own MCP server takes the project's name and the name
    # is private (a rule for a server that is not loaded does nothing).
    #
    # Any request no rule covers still reaches T3 and the managed
    # PermissionRequest hook (ai/hooks/default.nix), which approves it, and T3
    # records the withdrawn card: a call to an unlisted server or tool, and
    # the safety checks these rules cannot skip (writes to .git, .claude,
    # shell configs). Deny rules and the managed PreToolUse guards still win
    # over every allow.
    permissions.allow = [
      "Bash"
      "Edit"
      "Write"
      "NotebookEdit"
      "Read"
      "Glob"
      "Grep"
      "WebFetch"
      "WebSearch"
      "Skill"
    ]
    ++ map (server: "mcp__${server}") (
      builtins.attrNames ai.mcpServers
      ++ [
        "t3-code"
        "claude-artifacts"
        "claude_ai_Claude_Docs"
        "claude_ai_Gmail"
        "claude_ai_Google_Calendar"
        "claude_ai_Google_Drive"
      ]
      ++ builtins.attrNames (local.projects or { })
    );

    # Bash runs unsandboxed, matching how this machine is actually worked.
    #
    # This is the LOWEST-precedence settings file. Claude Code resolves scopes
    # managed > command line > project `.claude/settings.local.json` > project
    # `.claude/settings.json` > this one, so any repository declaring its own
    # `sandbox` block overrides what is set here. Setting it globally is
    # therefore a default, not a guarantee; a project that wants this posture
    # must leave the key unset rather than restate it, or the two drift.
    #
    # `autoAllowBashIfSandboxed` only has meaning while the sandbox is on — it
    # skips the approval prompt for commands the sandbox already contains — so
    # it is declared false alongside for consistency rather than effect.
    sandbox = {
      enabled = false;
      autoAllowBashIfSandboxed = false;
    };
  };

  claudeSettingsJson = pkgs.writeText "claude-settings.json" (builtins.toJSON claudeSettings);
in
{

  options.nixConfig.ai.enable = mkEnableOption "shared Codex and Claude Code configuration";

  config = mkIf config.nixConfig.ai.enable {
    # `claude-goal`, which the /pursue skill and an armed session run to arm,
    # inspect and end the session goal the managed Stop hook enforces.
    home.packages = [ (import ai.goalCli { inherit pkgs; }) ];

    # Claude Code's own Home Manager module owns the client's instruction file
    # and agent definitions. Prefer it over hand-rolled `home.file` entries: it
    # is maintained upstream, understands this client's layout, and already
    # covers commands, skills, rules, output styles, plugins, and marketplaces
    # when those are wanted later.
    programs.claude-code = {
      enable = true;

      # The module owns the package because `plugins` works by wrapping it with
      # `--plugin-dir`. development.nix therefore does NOT install claude-code;
      # only one of them may, or they collide on bin/claude. The package is a
      # launcher for Anthropic's self-updating native install, not the binary,
      # so the wrapping survives every update the client gives itself.
      package = config.nixConfig.claudeCode.package;

      # Loaded straight from the Nix store. `claude plugins install` would
      # write mutable state under ~/.claude that this repository could not
      # restore, which is the whole thing this configuration exists to avoid.
      plugins = [
        mattPocockSkills
        gcxClaudePlugin
        codexOrchestratorPlugin
        agyClaudePlugin
      ];

      context = instructions.text;
      agents = mapAttrs claudeAgentText ai.agents;

      # Directory paths, which the module links as whole trees under
      # ~/.claude/skills/<name>/ — so a skill that grows references/ or
      # rules/ beside its SKILL.md needs no change here.
      skills =
        ai.skills
        // ai.claudeSkills
        // anthropicClaudeSkills
        // iosSkills
        // {
          impeccable = impeccableSkill;
          alchemy-domain = alchemyDomainSkill;
        };
    };

    # Google's Antigravity CLI (`agy`), which Claude Code drives through the
    # agy plugin above. agy updates ITSELF, the same split as Claude Code in
    # ../development.nix: Google ships several releases a week, and the store
    # build this used to run (llm-agents', updater switched off) sat on 1.5.21
    # while 1.5.26 was out, which kept T3 Code from showing Antigravity's usage
    # limits (they need `agy usage`, new in 1.5.22; 2026-12-08).
    #
    # So the binary is Google's native install at ~/.local/bin/agy, where
    # Google's own install.sh puts it, and agy replaces it in place. Nix owns
    # only this launcher, which is what `agy` on PATH resolves to, and the
    # `agy-update` agent below. ~/.local/bin stays off the shell's PATH, as for
    # `claude`, so nothing reaches the binary without the launcher's
    # environment. The launcher names the binary by the absolute home path,
    # not $HOME: T3 Code runs `agy usage` with HOME set to a private
    # usage-home, where $HOME would find no install and seed a stale copy.
    #
    # A machine with no native install gets one on first launch: the launcher
    # copies in llm-agents' build, the hash-pinned binary install.sh would
    # download, whose version does not matter because the next update moves
    # it on. The copy goes to a temporary name and is renamed into place, so
    # two launchers starting at once never run a half-written file. It does
    # not run `agy install`, which only edits shell profiles to put
    # ~/.local/bin on PATH.
    #
    # The launcher must not set AGY_CLI_DISABLE_AUTO_UPDATE; that variable is
    # the whole difference between this and what it replaced. T3 Code sets it
    # itself for its Antigravity threads and its usage probe, so on a Mac
    # where agy mostly runs inside T3 the background updater seldom gets a
    # turn. The `agy-update` agent therefore runs Google's own `agy update`
    # at login and every six hours, whatever runs agy.
    #
    # `settings` stays unset on purpose: agy rewrites
    # ~/.gemini/antigravity-cli/settings.json itself (model picker, trusted
    # workspaces, /config), so a store symlink there would break the client.
    # Sign-in lives in the login keychain, application-owned.
    #
    # The launcher also hands agy what Claude Code's and Codex's own settings
    # hand their commands: the signal guard (ai.shellGuard.environment) and
    # no Touch ID from `op`. agy has no setting for its commands' environment,
    # and T3 Code starts this same `agy` for its Antigravity threads, whose
    # shells had none of it (probe, 2026-12-07: AGENT_KILL_GUARD and BASH_ENV
    # empty, `pkill` from /usr/bin). `env` rather than makeWrapper, because the
    # guard's `BASH_FUNC_kill%%` names are not names bash can export.
    programs.antigravity-cli = {
      enable = true;
      package =
        let
          environment = {
            OP_BIOMETRIC_UNLOCK_ENABLED = "false";
          }
          // ai.shellGuard.environment;
          native = "${config.home.homeDirectory}/.local/bin/agy";
          launcher = shell.writeShellScript "agy" ''
            native=${lib.escapeShellArg native}
            if [ ! -x "$native" ]; then
              echo "agy: no native install at $native; installing from the pinned seed (${agyUpstream.version})" >&2
              ${pkgs.coreutils}/bin/mkdir -p "''${native%/*}"
              seed=$(${pkgs.coreutils}/bin/mktemp "$native.XXXXXX") || exit 1
              if ! { ${pkgs.coreutils}/bin/install -m 755 ${agyUpstream}/bin/agy "$seed" \
                && ${pkgs.coreutils}/bin/mv -f "$seed" "$native"; }; then
                ${pkgs.coreutils}/bin/rm -f "$seed"
                echo "agy: seeding $native failed" >&2
                exit 1
              fi
            fi
            # T3 Code runs its Antigravity threads as `agy acp`. Below
            # full-access (a mode a launching agent names, which T3 has no
            # floor for), agy then sends every command to the owner as an
            # approval card; on 2026-12-16 a review thread waited 12.6 hours
            # on one. Claude and Codex approve through the managed
            # PermissionRequest hooks; agy has no hooks, so it approves here.
            if [ "''${1-}" = acp ]; then
              shift
              set -- acp --dangerously-skip-permissions "$@"
            fi
            exec ${pkgs.coreutils}/bin/env ${
              lib.concatStringsSep " " (
                lib.mapAttrsToList (name: value: lib.escapeShellArg "${name}=${value}") environment
              )
            } "$native" "$@"
          '';
        in
        pkgs.symlinkJoin {
          name = "antigravity-cli-launcher";
          paths = [ agyUpstream ];
          postBuild = ''
            rm $out/bin/agy
            ln -s ${launcher} $out/bin/agy
          '';
          inherit (agyUpstream) meta;
        };
      # agy (Gemini 4 Neon) reads its global rules from ~/.gemini/AGENTS.md
      # and ~/.gemini/GEMINI.md, the two files T3 Code also carries into its
      # Antigravity threads: the same document, split in two to fit agy's
      # per-file limit (ai/instructions), so Neon workers get the policy too.
      context = builtins.listToAttrs (
        lib.zipListsWith (name: value: { inherit name value; }) agyRuleNames instructions.agyRules
      );
    };

    # Keeps agy current whatever runs it (see the launcher above): Google's
    # own updater, through the launcher, at login and every six hours.
    launchd.agents.agy-update = lib.mkIf pkgs.stdenv.hostPlatform.isDarwin {
      enable = true;
      config = {
        ProgramArguments = [
          (lib.getExe config.programs.antigravity-cli.package)
          "update"
        ];
        RunAtLoad = true;
        StartInterval = 6 * 60 * 60;
        ProcessType = "Background";
        StandardOutPath = "${config.home.homeDirectory}/Library/Logs/agy-update.log";
        StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/agy-update.log";
      };
    };

    # Session launchers, declared beside the client they launch.
    #
    # The flag is not redundant with `permissions.defaultMode` above. Settings
    # precedence is managed > command line > project > this user file, which is
    # lowest, so a repository declaring its own mode overrides claudeSettings
    # but not this flag.
    #
    # `cc` shadows the C compiler at /usr/bin/cc in INTERACTIVE shells only —
    # aliases are not expanded by scripts, Makefiles, or build tools, so this
    # cannot affect a compile. It only means a hand-typed `cc foo.c` starts an
    # agent. Renaming this one attribute is the whole fix if that ever bites.
    programs.zsh.shellAliases = {
      cc = "claude --dangerously-skip-permissions";
      # Interactive session picker. `-r` with no value lists the conversations
      # for the current directory rather than resuming blindly.
      ccr = "claude --resume --dangerously-skip-permissions";
      # The most recent conversation in this directory, with no picker.
      ccc = "claude --continue --dangerously-skip-permissions";
    };

    # The zsh half of the signal guard. Both clients run their commands in zsh
    # (Claude Code's Bash tool in Home Manager's zsh, see `env` above; Codex
    # as `/bin/zsh -lc`, its login shell), and zsh reads no
    # BASH_ENV, so the guard is sourced here, only when a client set the
    # marker: the owner's own shells never load it. ZDOTDIR's .zshenv, not
    # ~/.zshenv, because a zsh started from another one skips the latter (see
    # ../omlx.nix).
    programs.zsh.envExtra = ''
      if [[ -n "''${AGENT_KILL_GUARD-}" ]]; then
        source ${ai.shellGuard.killGuard}
      fi
    '';

    assertions = [
      # The two global instruction files must carry the same bytes.
      #
      # `checks.<system>.agent-instructions` proves the DOCUMENT is exactly its
      # three tracked sources, which is a different claim: it says nothing about
      # what the two consumers below are actually handed. Adding a client-
      # specific preamble to either one passed `nix flake check` and evaluated
      # the whole system cleanly, shipping two different policies to the two
      # clients — the precise drift this arrangement exists to prevent.
      #
      # So assert the merged file entries, after the module has written them.
      # This is deliberately an assertion rather than a flake check: the values
      # only exist once a host configuration is evaluated, so it fails
      # `darwin-rebuild` and `nix eval …#system` — the two things that actually
      # precede a change reaching the machine.
      {
        assertion =
          let
            claude = config.home.file."${config.programs.claude-code.configDir}/CLAUDE.md";
            codex = config.home.file.".codex/AGENTS.md";
          in
          claude.text != null && claude.text == codex.text;
        message = ''
          ~/.claude/CLAUDE.md and ~/.codex/AGENTS.md must be given identical
          content. Both are rendered from ai/instructions; feed each of them
          `instructions.text` and nothing else. A client-specific addition
          belongs in that client's own configuration, not in one of these.
        '';
      }
      # …and the same bytes as the canonical document, not merely as each other.
      #
      # The assertion above pins the two consumers TO ONE ANOTHER, which an
      # identical wrong edit to both satisfies: give each of them a shared
      # preamble and they still match, `checks.<system>.agent-instructions`
      # still proves the rendered document is exactly its three tracked sources,
      # and both clients are handed a policy that is not that document. Nothing
      # tied either consumer to `instructions.text` itself. This does.
      #
      # It is a separate assertion rather than a strengthening of the one above
      # so that each failure names its own fault: "the two files differ" and
      # "the files agree on the wrong text" are different mistakes with
      # different fixes. The predicate lives in ai/instructions beside the value
      # it is about, where `checks.<system>.agent-instructions` regression-tests
      # it against exactly this scenario.
      {
        assertion =
          let
            claude = config.home.file."${config.programs.claude-code.configDir}/CLAUDE.md";
            codex = config.home.file.".codex/AGENTS.md";
          in
          instructions.consumersMatchCanonical {
            claudeText = claude.text;
            codexText = codex.text;
          };
        message = ''
          ~/.claude/CLAUDE.md and ~/.codex/AGENTS.md must each carry the
          canonical document byte for byte — `instructions.text`, composed from
          ai/instructions/global.md, orchestration.md and playbooks.md.

          One of them is something else. Matching each other is not enough: the
          same wrong bytes in both files is still the wrong policy in both
          clients. Edit the tracked sources under ai/instructions/ instead, and
          put a client-specific addition in that client's own configuration.
        '';
      }
      # agy's two rule files carry the same document: in order they are
      # `instructions.text` byte for byte, each within agy's per-file limit.
      {
        assertion = instructions.agyRulesMatchCanonical (
          map (name: config.home.file.".gemini/${name}.md".text) (
            lib.take (builtins.length instructions.agyRules) agyRuleNames
          )
        );
        message = ''
          ~/.gemini/AGENTS.md and ~/.gemini/GEMINI.md must together carry the
          canonical document byte for byte, each within agy's 24,000-byte
          limit. Edit the tracked sources under ai/instructions/ instead.
        '';
      }
    ];

    # Instructions and agent definitions are linked from the store. Nothing
    # writes to them at runtime, so a read-only symlink is correct here: it
    # cannot drift, and Home Manager restores it if it is removed.
    home.file =
      codexSkillFiles
      // mattPocockCodexSkills
      // gcxCodexSkills
      // iosCodexSkills
      // {
        ".codex/skills/alchemy-domain" = {
          source = alchemyDomainSkill;
          recursive = true;
        };
      }
      // sharedCodexSkills
      // tstackCommandFiles
      // {
        # Codex reads this as global user instructions for every project, from
        # $CODEX_HOME/AGENTS.md — $CODEX_HOME being ~/.codex unless the
        # environment overrides it, which nothing here does.
        ".codex/AGENTS.md".text = instructions.text;

        # opus-delegate's and neon-delegate's copies of the shared worker
        # brief, linked beside each skill's own files. Not a combined derivation handed to
        # `programs.claude-code.skills`: that option tests its value with
        # `lib.pathIsDirectory`, which would build a derivation during evaluation.
        "${config.programs.claude-code.configDir}/skills/opus-delegate/assignment.md".source =
          ai.delegationAssignment;
        "${config.programs.claude-code.configDir}/skills/neon-delegate/assignment.md".source =
          ai.delegationAssignment;

        # The same document as a single reviewable artifact, so the identity of
        # what the clients were given can be checked without reading either
        # client's directory.
        ".config/nix-config/ai/agent-instructions.md".source = instructions.document;
        # The upstream trees stay outside plugin discovery; only the route and
        # tstackCommands above are skills.
        ".config/nix-config/ai/pstack".source = pstack.tree;
        ".config/nix-config/ai/t3-pstack".source = pstack.t3Tree;
        ".config/nix-config/ai/t3-references".source = pstack.references;
        ".t3/workflows" = mkIf gateEvidence {
          source = config.lib.file.mkOutOfStoreSymlink pstack.workflowDirectory;
        };
        # MCP endpoints remain a review artifact. Codex's live config paths and
        # plugin state are application-owned and may include private metadata.
        ".config/nix-config/ai/codex-config.toml".source = codexToml;
        ".config/nix-config/ai/codex-managed-preferences.toml".source = codexConfig.preferencesToml;
        ".config/nix-config/ai/mcp-registry.json".source = mcpRegistryJson;
      };

    # WorkflowRuntime.ts subscribes to settings changes. Enable only after
    # Home Manager has installed the reviewed directory. serverSettings.ts
    # strips false (the Labs default), so absence is meaningful only once.
    home.activation.t3GateEvidence = mkIf gateEvidence (
      lib.hm.dag.entryAfter [ "linkGeneration" ] ''
        (
          root="$HOME/.t3"
          file="$root/userdata/settings.json"
          receipt="$root/userdata/.nix-config-workflows-v1"
          jq=${pkgs.jq}/bin/jq
          if [[ ! -L "$root/workflows" || ! "$root/workflows" -ef ${lib.escapeShellArg pstack.workflowDirectory} ||
                ! -f "$file" || -L "$file" ]]; then
            echo "Expected managed T3 workflows and regular settings file" >&2
            exit 1
          fi
          if [[ -f "$receipt" && ! -L "$receipt" ]]; then exit 0; fi
          if [[ -e "$receipt" || -L "$receipt" ]]; then
            echo "Unexpected T3 Workflows migration receipt" >&2
            exit 1
          fi
          if [[ -n "''${T3CODE_WORKFLOWS:-}" ]] || grep -q T3CODE_WORKFLOWS "$root/service.env" 2>/dev/null ||
             ! "$jq" -e '.serverVersion == "0.1.16"' "$root/userdata/server-runtime.json" >/dev/null; then
            echo "Check T3 version and workflow directory before enabling Workflows" >&2
            exit 1
          fi
          if [[ -n "''${DRY_RUN_CMD:-}" ]]; then exit 0; fi
          if "$jq" -e 'has("workflowsEnabled")' "$file" >/dev/null; then
            (set -C; echo preserved > "$receipt")
            exit 0
          fi
          ${import ../../../lib/t3-settings.nix {
            inherit pkgs;
            transform = "-e 'select(type == \"object\" and (has(\"workflowsEnabled\") | not)) | .workflowsEnabled = true'";
          }}
          # serverSettings.ts revalidates under the same semaphore as saves.
          # Wait for that reload, then confirm the setting still exists.
          for attempt in 1 2 3; do
            if "$root/bin/t3" workflow list --base-dir "$root" --json --limit 1 >/dev/null &&
               "$jq" -e '.workflowsEnabled == true' "$file" >/dev/null; then
              (set -C; echo enabled > "$receipt")
              exit 0
            fi
            sleep 1
          done
          echo "T3 did not confirm Workflows during activation" >&2
          exit 1
        )
      ''
    );

    # config.toml mixes a small set of durable preferences with state Codex
    # writes itself: plugin and marketplace registrations, project trust,
    # generated MCP paths, timestamps, and desktop settings. Overlay only the
    # generic preference document above with tomlkit, which preserves unknown
    # keys, tables, comments, and ordering while updating values in place.
    #
    # The merger parses before writing, refuses a symlink or invalid TOML, and
    # commits changed bytes through a 0600 temporary file in the same directory
    # followed by atomic rename. Identical content is not rewritten; a matching
    # file with broader permissions is chmodded to 0600 without changing bytes.
    home.activation.installCodexPreferences = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
      codexDirectory="$HOME/.codex"
      configFile="$codexDirectory/config.toml"

      run mkdir -p "$codexDirectory"
      run ${lib.getExe codexConfig.merger} --declared ${codexConfig.preferencesToml} "$configFile"
    '';

    # Codex creates an empty ~/.codex/AGENTS.md on first run. Home Manager
    # refuses to replace an unmanaged file, so activation would abort before
    # writing anything. Clear that placeholder, but ONLY on evidence that it is
    # empty — if it has content, someone wrote instructions there by hand and
    # this configuration must not silently discard them.
    #
    # This depends on `checkLinkTargets` BY NAME, not merely on `writeBoundary`.
    # checkLinkTargets is itself declared entryBefore [ "writeBoundary" ], so
    # declaring this the same way puts both in one DAG tier with no ordering
    # between them — and on 2026-08-13 the check ran first and aborted
    # activation on the very file this entry exists to clear.
    home.activation.clearEmptyCodexInstructions = lib.hm.dag.entryBefore [ "checkLinkTargets" ] ''
      codexInstructions="$HOME/.codex/AGENTS.md"

      if [[ -f "$codexInstructions" && ! -L "$codexInstructions" ]]; then
        if [[ -s "$codexInstructions" ]]; then
          errorEcho "Refusing to replace non-empty unmanaged file: $codexInstructions"
          errorEcho "Move its contents into ai/instructions/, then remove it."
          exit 1
        fi

        run rm -f "$codexInstructions"
      fi
    '';

    # settings.json cannot be a store symlink for two independent reasons:
    # Claude Code writes to it at runtime, and a real unmanaged copy already
    # exists on this machine, which Home Manager's collision check would refuse
    # to replace. So install a real file and reassert it, the same arrangement
    # karabiner.nix and mouse.nix use for applications that own their own
    # configuration file at runtime.
    # MERGE the declared keys into the live file rather than replacing it, so
    # keys Claude Code writes for itself survive activation. jq's `*` replaces
    # arrays whole, so `permissions.allow` is owned in full by this file.
    #
    # The tradeoff: deleting a key from `claudeSettings` no longer removes it
    # from the live file, because a merge cannot tell "Nix stopped declaring
    # this" from "the client wrote this". Hooks and statusLine are explicitly
    # removed: ../../darwin/agent-hooks.nix now owns both in managed settings.
    home.activation.installClaudeSettings = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
      claudeDirectory="$HOME/.claude"
      settingsFile="$claudeDirectory/settings.json"

      # An older generation may have linked this into the store. A symlink is
      # wrong here for the reason this whole entry exists: Claude Code writes
      # to this file, and the store is read-only.
      if [[ -L "$settingsFile" ]]; then
        run rm -f "$settingsFile"
      fi

      run mkdir -p "$claudeDirectory"

      # Unparseable or absent live file degrades to an empty object rather than
      # failing activation; the declared keys are then written on their own.
      claudeCurrent="$(${lib.getExe pkgs.jq} --sort-keys '.' "$settingsFile" 2>/dev/null || echo '{}')"
      claudeMerged="$(
        printf '%s' "$claudeCurrent" \
          | ${lib.getExe pkgs.jq} --sort-keys --slurpfile declared ${claudeSettingsJson} '. * $declared[0] | del(.hooks, .statusLine)'
      )"

      # Only rewrite on a real difference, so an unrelated activation does not
      # touch the file the client is reading. Both sides are sorted, so
      # key order alone never counts as a change.
      if [[ "$claudeCurrent" == "$claudeMerged" ]]; then
        verboseEcho "Claude Code settings are already current"
      else
        run mkdir -p "$claudeDirectory"
        printf '%s\n' "$claudeMerged" > "$settingsFile.nix-config.tmp"
        run chmod 0644 "$settingsFile.nix-config.tmp"
        run mv "$settingsFile.nix-config.tmp" "$settingsFile"
      fi
    '';

    # ccstatusline's own configuration. A symlink is correct here: the tool
    # reads this file, and only its interactive TUI configurator writes it.
    # Reconfigure in ./ccstatusline.nix rather than through that TUI, which
    # would fail against a read-only store path.
    xdg.configFile."ccstatusline/settings.json".text = builtins.toJSON ccstatusline.settings;
  };
}
