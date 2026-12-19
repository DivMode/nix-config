{
  config,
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

  # Retire the removed gate-evidence pilot (#446). Remove its definitions
  # directory only while it still holds exactly what its installer published:
  # root-owned, and the definitions matching the receipt beside them.
  retireWorkflows = shell.writeShellApplication {
    name = "retire-t3code-workflows";
    text = ''
      retired=${lib.escapeShellArg "${directory}/nix-config-workflows"}
      if [[ ! -e "$retired" && ! -L "$retired" ]]; then exit 0; fi
      if [[ -L "$retired" || $(/usr/bin/stat -f '%u' "$retired") != 0 ||
            -L "$retired/sha256" || ! -f "$retired/sha256" ||
            $(${config.nix.package}/bin/nix-hash --type sha256 "$retired/definitions") != "$(<"$retired/sha256")" ]]; then
        echo "Refusing to remove an unmanaged T3 workflow directory: $retired" >&2
        exit 1
      fi
      /bin/chmod -R u+w "$retired"
      /bin/rm -r "$retired"
    '';
  };
in
{
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    echo "installing the T3 Code machine policy..."
    ${lib.getExe installPolicy}
    ${lib.getExe retireWorkflows}
  '';
}
