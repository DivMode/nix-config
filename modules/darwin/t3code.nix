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
  policy = pkgs.writeText "t3code-policy.json" (
    builtins.toJSON {
      schemaVersion = 1;
      organization = "nix-config";
      settings."providerInstances.claudeAgent" = managedInstance "claudeAgent";
      settings."providerInstances.codex" = managedInstance "codex";
      settings."providerInstances.antigravity" = managedInstance "antigravity";
      settings.defaultModelSelection = unlocked {
        instanceId = "codex";
        model = "gpt-6.3-astra";
        options = [
          {
            id = "reasoningEffort";
            value = "xhigh";
          }
          {
            id = "serviceTier";
            value = "default";
          }
        ];
      };
      settings.favorites = unlocked [
        {
          provider = "codex";
          model = "gpt-6.3-astra";
        }
      ];
      # Every thread T3 starts on its own (the composer, schedules, workflows,
      # an MCP launch that names no mode) runs with full access: the owner
      # never answers approval prompts. T3's own default is already
      # full-access; locking it keeps Settings and per-project overrides from
      # lowering it. T3 has no floor for a mode a launcher names explicitly,
      # so Claude threads also carry allow rules (modules/home/ai/default.nix)
      # and Claude and Codex threads approve every permission request through
      # the managed PermissionRequest hooks (ai/hooks/default.nix); Antigravity
      # threads run `agy acp --dangerously-skip-permissions` (the agy launcher
      # in modules/home/ai/default.nix), since agy has no hooks.
      settings.defaultRuntimeMode = {
        value = "full-access";
        locked = true;
      };
      settings.idleCompaction = unlocked "onReturn";
      settings.snoozeLimitedThreads = unlocked true;
      settings.autoResumeLimitedThreads = unlocked true;
      settings.sidebarAutoSettleKeepPullRequests = unlocked true;
      settings.githubStarPromptDismissed = unlocked true;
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

  gateHistory = local.t3Code.gateHistory or null;
  pstack = import ai.pstack {
    inherit inputs pkgs;
    history =
      if gateHistory == null then
        null
      else
        {
          inherit (gateHistory) repositoryId workflowId gateBlob;
          inherit (local.githubRunners) repository;
          gh = bin "gh";
        };
  };

  # On 0.1.16 WorkflowRuntime.reload read the new directory but import()
  # resolved gate-history.ts under the previous store path (ENOENT). Keep
  # every component of the resolved path stable, including the files.
  # Exchange the complete set so the watcher never sees partial writes.
  installWorkflows = shell.writeShellApplication {
    name = "install-t3code-workflows";
    text = ''
      dest=${lib.escapeShellArg (builtins.dirOf pstack.workflowDirectory)}
      definitions="$dest/definitions"
      receipt="$dest/sha256"
      hash=${config.nix.package}/bin/nix-hash
      expected=$("$hash" --type sha256 ${pstack.workflows})
      if [[ -L "$dest" || $(/usr/bin/stat -f '%u:%Lp' "${directory}") != 0:755 ]]; then
        echo "Unsafe T3 workflow directory" >&2
        exit 1
      fi
      if [[ -e "$dest" ]]; then
        shopt -s dotglob
        members=("$dest"/*)
        if [[ ! -d "$dest" || $(/usr/bin/stat -f '%u:%Lp' "$dest") != 0:555 ||
              ''${#members[@]} != 2 || -L "$definitions" || ! -d "$definitions" ||
              $(/usr/bin/stat -f '%u:%Lp' "$definitions") != 0:555 ||
              -L "$receipt" || ! -f "$receipt" || $(/usr/bin/stat -f '%u:%Lp' "$receipt") != 0:444 ]]; then
          echo "Refusing an unmanaged T3 workflow directory" >&2
          exit 1
        fi
        for file in "$definitions"/*; do
          [[ "$file" == *.ts && -f "$file" && ! -L "$file" && $(/usr/bin/stat -f '%u:%Lp' "$file") == 0:444 ]]
        done
        actual=$("$hash" --type sha256 "$definitions")
        if [[ "$actual" != "$(<"$receipt")" ]]; then
          echo "Managed T3 workflow contents changed outside activation" >&2
          exit 1
        fi
        if [[ "$actual" == "$expected" ]]; then exit 0; fi
      fi
      # Publish the receipt with its definitions, including on first install.
      next=$(/usr/bin/mktemp -d "$dest.XXXXXX")
      /bin/mkdir "$next/definitions"
      /usr/bin/install -m 0444 ${pstack.workflows}/*.ts "$next/definitions/"
      /usr/bin/printf '%s\n' "$expected" > "$next/sha256"
      /bin/chmod 0444 "$next/sha256"
      /bin/chmod 0555 "$next/definitions" "$next"
      [[ $("$hash" --type sha256 "$next/definitions") == "$expected" ]]
      if [[ -d "$dest" ]]; then
        ${pkgs.coreutils}/bin/mv -T --exchange --no-copy "$next" "$dest"
        [[ $("$hash" --type sha256 "$next/definitions") == "$actual" ]]
        /bin/rm "$next"/definitions/*.ts "$next/sha256"
        /bin/rmdir "$next/definitions" "$next"
      else
        ${pkgs.coreutils}/bin/mv -T --no-copy --update=none-fail "$next" "$dest"
      fi
    '';
  };

  # Expose only the read-only mode, independently of the one-shot handoff.
  handoff = import ../home/t3-service-handoff/package.nix { inherit pkgs; };
  workflowCheck = shell.writeShellScriptBin "t3-workflows-check" ''
    set -eu
    export TZ=UTC LC_ALL=C
    root=${lib.escapeShellArg "${local.homeDirectory}/.t3"}
    definitions=${lib.escapeShellArg pstack.workflowDirectory}
    hash=${config.nix.package}/bin/nix-hash
    if [[ ! -L "$root/workflows" || ! "$root/workflows" -ef "$definitions" ||
          -L "$definitions" || ! -d "$definitions" ]]; then
      echo "blocked: expected the managed workflow directory" >&2
      exit 1
    fi
    actual=$("$hash" --type sha256 "$definitions")
    expected=$("$hash" --type sha256 ${pstack.workflows})
    if [[ "$actual" != "$expected" || "$actual" != "$(<"$definitions/../sha256")" ]]; then
      echo "blocked: installed workflows do not match the managed set" >&2
      exit 1
    fi
    exec ${lib.getExe handoff} workflows "$root" "$definitions" "$@"
  '';

  # T3 v0.1.15's serverSettings.ts watches settings.json and gives saved
  # choices precedence over unlocked defaults. Carry a saved copy of the old
  # default forward only when the policy changes. Leave custom choices alone.
  migrateDefault = shell.writeShellApplication {
    name = "migrate-t3code-default";
    text = ''
      file="$HOME/.t3/userdata/settings.json"
      if [[ ! -f "$file" || -L "$file" ]]; then exit 0; fi
      ${import ../../lib/t3-settings.nix {
        inherit pkgs;
        transform = ''
          --slurpfile old ${lib.escapeShellArg target} --slurpfile new ${policy} '
            $old[0].settings.defaultModelSelection.value as $previous |
            $new[0].settings.defaultModelSelection.value as $desired |
            select($previous != null and .defaultModelSelection == $previous and $previous != $desired) |
            .defaultModelSelection = $desired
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
  environment.systemPackages = lib.optional (
    (local.t3Code.gateEvidence or false) && gateHistory != null
  ) workflowCheck;
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    echo "installing the T3 Code machine policy..."
    ${lib.getExe installPolicy}
    ${lib.optionalString (local.t3Code.gateEvidence or false) (lib.getExe installWorkflows)}
  '';
}
