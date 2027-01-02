{
  ai,
  host,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  # T3 Code (the `t3-code` cask in ./homebrew.nix) is the control plane for
  # the lead-agent setup: one thread hands work to Claude, Codex and
  # Antigravity threads in their own worktrees (`delegate_task`), scheduled
  # tasks start work on a timer, and finished threads land in its inbox.
  #
  # It reads this machine policy at startup (docs/user/managed-policy.md in
  # pingdotgg/t3code). Alongside portable user defaults it enforces:
  #
  # - Telemetry off. T3 Code sends product usage events by default, and until
  #   v0.1.12 (2026-11-25; pingdotgg/t3code#42299) it read the account IDs in
  #   ~/.claude.json and ~/.codex/auth.json and sent their unsalted hashes.
  #   `telemetry: false` turns off usage events and relay tracing for the
  #   server, the desktop app and the browsers it opens. The file must exist
  #   before the app first starts, so it is installed by activation.
  # - Our agents, not T3's. Each provider is pinned to this machine's own
  #   launcher, so a T3 thread runs the same `claude` (managed hooks, guards,
  #   plugin dirs), `codex` (ChatGPT.app's CLI and its managed requirements)
  #   and `agy` as a terminal session. Locking `codex` also disables T3's
  #   ChatGPT-managed Codex runtime; pinning `agy` replaces its managed
  #   Antigravity download.
  #
  # T3 refuses to start on an invalid policy or one with keys newer than the
  # installed version, so change it only together with `t3 policy check`.
  bin = name: "/etc/profiles/per-user/${local.user}/bin/${name}";
  # The folder that holds this repository's checkout and the others.
  developer = builtins.dirOf local.projects.nixconfig;
  pinned = name: {
    locked = true;
    binaryPath = bin name;
  };
  # T3 policy check accepts usageAccess only on a whole locked instance.
  managedInstance = driver: {
    value = {
      inherit driver;
      enabled = true;
      usageAccess = "allowed";
    };
    locked = true;
  };
  unlocked = value: {
    inherit value;
    locked = false;
  };
  # T3 0.1.17 resumes suspended runs when enabled. Preserve a saved
  # opt-out, including when migrating the live server below.
  workflows = lib.optionalAttrs (local ? repositoryAudit) {
    settings.workflowsEnabled = unlocked true;
  };
  studio = lib.optionalAttrs (host == "example-mac") {
    # T3 0.1.18 checks merge status, thread activity and terminals. Its
    # default retention rule would discard ignored files such as .env.
    # Leave per-project opt-outs available.
    settings."storageCleanup.worktreeOnMerge" = unlocked true;
    settings."storageCleanup.worktreeKeepWhen" = unlocked "any-local-files";
  };
  policyJSON =
    base: builtins.toJSON (lib.recursiveUpdate (lib.recursiveUpdate base workflows) studio);
  policy = pkgs.writeText "t3code-policy.json" (
    # Keep host-only settings out of the shared defaults.
    policyJSON {
      schemaVersion = 1;
      organization = "nix-config";
      settings."providerInstances.claudeAgent" = managedInstance "claudeAgent";
      settings."providerInstances.codex" = managedInstance "codex";
      settings."providerInstances.antigravity" = managedInstance "antigravity";
      # Use full Cohere Transcribe 2 on every Mac. T3 downloads its own copy
      # separately from FluidVoice. Each client controls transcript cleanup.
      settings.speechModelId = unlocked "handy-computer/cohere-transcribe-2.0-gguf";
      settings.defaultModelSelection = unlocked {
        instanceId = "codex";
        inherit (ai.codexDefaults) model;
        options = [
          {
            id = "reasoningEffort";
            value = ai.codexDefaults.reasoningEffort;
          }
          {
            id = "serviceTier";
            value = ai.codexDefaults.serviceTier;
          }
        ];
      };
      # The favorite follows the default: T3 also marks it `favorite` in the
      # model list agents read before they delegate (orchestrator_capabilities).
      settings.favorites = unlocked [
        {
          provider = "codex";
          inherit (ai.codexDefaults) model;
        }
      ];
      # T3 starts a thread in its default runtime mode, full access, unless a
      # mode is chosen: the owner never answers approval prompts. T3's own
      # default is already full-access; locking it keeps Settings and
      # per-project overrides from lowering it. It is only a default: the
      # composer's permission picker still sets a thread's mode, an MCP
      # launch that names no mode, or `inherit`, takes the caller's mode, a
      # task an agent schedules keeps the caller's, a fork copies its source
      # thread's, and T3 has no floor for a mode a launch names:
      # `limits.maxRuntimeMode` (v0.1.17, packages/contracts/src/
      # managedPolicy.ts) is only a ceiling, and full-access is the top mode.
      # So the managed `t3-runtime-mode` PreToolUse hooks for Claude and Codex
      # (ai/hooks/default.nix) pass a launch only when it names full-access,
      # which T3 refuses to a caller below it, and a schedule or fork only
      # from a full-access thread (owner, 2026-12-19: full access only). The
      # picker and Antigravity's agents are not covered. As a backstop for a
      # thread already below full access, Claude threads also carry allow
      # rules (modules/home/ai/default.nix), Claude and Codex threads approve
      # every permission request through the managed PermissionRequest hooks,
      # and Antigravity threads run `agy acp --dangerously-skip-permissions`
      # (the agy launcher in modules/home/ai/default.nix).
      settings.defaultRuntimeMode = {
        value = "full-access";
        locked = true;
      };
      settings.idleCompaction = unlocked "onReturn";
      # The usage cache otherwise drops entries after 92 days (`t3 policy
      # settings` on 0.1.17 and 0.1.18). This is separate from thread text.
      settings.usageHistoryRetentionDays = {
        value = "unlimited";
        locked = true;
      };
      settings.snoozeLimitedThreads = unlocked true;
      # Off, T3's own default. On, T3 tells threads that a usage limit stopped
      # to continue once the limit resets, unless they are settled or
      # archived. That includes delegated ones whose brief has gone to the
      # next provider: on 2026-12-29 about 300 superseded Neon reviews
      # restarted together, most of them workflow steps, used up the new
      # quota, and those that failed were due again at the next reset. A
      # thread that should continue by itself has its own "Resume at reset"
      # button. Turning this off does not cancel a restart that is already
      # due; settling the thread does.
      settings.autoResumeLimitedThreads = unlocked false;
      settings.sidebarAutoSettleKeepPullRequests = unlocked true;
      settings.githubStarPromptDismissed = unlocked true;
      # Keep agents on the regular browser instead of T3's shared browser.
      settings.enableAgentBrowserAccess = {
        value = false;
        locked = true;
      };
      # Device hub: iOS Simulators in T3's Device panel, and agent access to
      # them through the device tools (device_list, device_open,
      # device_screenshot) driving Callstack's agent-device, which T3 installs
      # itself on first use. The owner tests the native iPhone app this way,
      # including remotely over T3 Connect. Both default to off in T3 v0.1.17
      # (server settings schema: enableDeviceSupport, enableAgentDeviceAccess).
      # Unlocked, so Settings > Integrations > Devices can still turn them off.
      # The Device panel shows its setup screen instead of the device until
      # deviceOnboardingCompleted is true (DevicePanel in T3 v0.1.17's client;
      # Integrations sets it when the hub is turned on there).
      settings.enableDeviceSupport = unlocked true;
      settings.enableAgentDeviceAccess = unlocked true;
      settings.deviceOnboardingCompleted = unlocked true;
      # Checkouts live in the folder that holds this repository's checkout, not
      # under the home folder where the Add Project browser opens by default.
      # Unlocked, it only replaces that default; Settings can still change it.
      settings.addProjectBaseDirectory = unlocked developer;
      # delegate_task worktrees default to ~/.t3/worktrees on the internal
      # disk, where source checkouts are not allowed; keep them beside the
      # checkouts instead. Locked so no thread can move them back.
      settings.worktreesDirectory = {
        value = "${developer}/t3-worktrees";
        locked = true;
      };
      limits = {
        telemetry = false;
        providers = {
          allowedDrivers = [
            "claudeAgent"
            "codex"
            "antigravity"
          ];
          instances = {
            claudeAgent = pinned "claude";
            codex = pinned "codex";
            antigravity = pinned "agy";
          };
        };
      };
    }
  );
  directory = "/Library/Application Support/T3Code";
  target = "${directory}/policy.json";
  receipt = "${directory}/.nix-config-policy.sha256";

  # T3 v0.1.15's serverSettings.ts watches settings.json and gives saved
  # choices precedence over unlocked defaults. When the policy default changes,
  # carry it to the running server even if it has no saved copy. Leave custom
  # choices alone.
  # Apply retention to the running server too, without restarting its agents,
  # and once, when the policy stops resuming limited threads, that as well.
  # T3 has no settings file until a setting is saved, and notices a new one.
  # deleteOldToolCalls defaults to false in 0.1.18. Reset an opt-in here
  # since 0.1.17 rejects that key in machine policy.
  migrateDefault = shell.writeShellApplication {
    name = "migrate-t3code-default";
    text = ''
      file="$HOME/.t3/userdata/settings.json"
      if [[ -d "''${file%/*}" && ! -e "$file" && ! -L "$file" ]]; then
        # Never over a file T3 saves in the meantime.
        (umask 077 && set -o noclobber && echo '{}' > "$file") 2> /dev/null || true
      fi
      if [[ ! -f "$file" || -L "$file" ]]; then exit 0; fi
      ${import ../../lib/t3-settings.nix {
        inherit pkgs;
        transform = ''
          --slurpfile old ${lib.escapeShellArg target} --slurpfile new ${policy} '
            . as $saved |
            reduce ("defaultModelSelection", "favorites", "speechModelId") as $key (.;
              $old[0].settings[$key].value as $previous |
              $new[0].settings[$key].value as $desired |
              if $previous != $desired and (.[$key] == null or .[$key] == $previous)
              then .[$key] = $desired else . end
            ) |
            .usageHistoryRetentionDays = $new[0].settings.usageHistoryRetentionDays.value |
            if $old[0].settings.autoResumeLimitedThreads.value == true
            then .autoResumeLimitedThreads = $new[0].settings.autoResumeLimitedThreads.value else . end |
            if $new[0].settings.workflowsEnabled.value == true and .workflowsEnabled == null
            then .workflowsEnabled = true else . end |
            if $new[0].settings["storageCleanup.worktreeOnMerge"].value == true
              and .storageCleanup.worktreeOnMerge == null
            then .storageCleanup.worktreeKeepWhen = $new[0].settings["storageCleanup.worktreeKeepWhen"].value |
              .storageCleanup.worktreeOnMerge = true
            else . end |
            if .deleteOldToolCalls == true then .deleteOldToolCalls = false else . end |
            select(. != $saved)
          '
        '';
      }}
    '';
  };

  # Install only bytes this repository wrote. A policy that someone else put
  # there (no receipt, or bytes the receipt does not match) stops activation.
  installPolicy = shell.writeShellApplication {
    name = "install-t3code-policy";
    text = ''
      directory=${lib.escapeShellArg directory}
      target=${lib.escapeShellArg target}
      receipt=${lib.escapeShellArg receipt}
      expected=$(/usr/bin/shasum -a 256 ${policy} | /usr/bin/awk '{ print $1 }')

      if [ -L "$directory" ] || [ -L "$target" ] || [ -L "$receipt" ]; then
        echo "Refusing to replace a symlink at the T3 Code policy" >&2
        exit 1
      fi
      if [ -e "$target" ]; then
        actual=$(/usr/bin/shasum -a 256 "$target" | /usr/bin/awk '{ print $1 }')
        if [ "$actual" = "$expected" ]; then
          exit 0
        fi
        if [ ! -f "$receipt" ] || [ "$(/bin/cat "$receipt")" != "$actual" ]; then
          echo "Refusing to overwrite a T3 Code policy not written by nix-config: $target" >&2
          exit 1
        fi
        /usr/bin/sudo -H -u ${lib.escapeShellArg local.user} -- ${lib.getExe migrateDefault}
      fi

      /usr/bin/install -d -o root -g wheel -m 0755 "$directory"
      temporary=$(/usr/bin/mktemp "$directory/.policy.XXXXXX")
      /usr/bin/install -o root -g wheel -m 0644 ${policy} "$temporary"
      /bin/mv -f "$temporary" "$target"
      /usr/bin/printf '%s\n' "$expected" > "$receipt"
      /bin/chmod 0644 "$receipt"
    '';
  };
in
{
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    echo "installing the T3 Code machine policy..."
    ${lib.getExe installPolicy}
  '';
}
