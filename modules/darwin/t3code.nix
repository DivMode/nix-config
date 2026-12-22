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
        instanceId = "claudeAgent";
        model = "claude-opus-5-6";
        options = [
          {
            id = "effort";
            value = "xhigh";
          }
        ];
      };
      # The favorite follows the default: T3 also marks it `favorite` in the
      # model list agents read before they delegate (orchestrator_capabilities).
      settings.favorites = unlocked [
        {
          provider = "claudeAgent";
          model = "claude-opus-5-6";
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
      settings.snoozeLimitedThreads = unlocked true;
      settings.autoResumeLimitedThreads = unlocked true;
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
  # choices precedence over unlocked defaults. Carry a saved copy of the old
  # default model or favorite forward, whole, only when the policy changes.
  # Leave custom choices alone.
  migrateDefault = shell.writeShellApplication {
    name = "migrate-t3code-default";
    text = ''
      file="$HOME/.t3/userdata/settings.json"
      if [[ ! -f "$file" || -L "$file" ]]; then exit 0; fi
      ${import ../../lib/t3-settings.nix {
        inherit pkgs;
        transform = ''
          --slurpfile old ${lib.escapeShellArg target} --slurpfile new ${policy} '
            . as $saved |
            reduce ("defaultModelSelection", "favorites") as $key (.;
              $old[0].settings[$key].value as $previous |
              if $previous != null and .[$key] == $previous
              then .[$key] = $new[0].settings[$key].value else . end
            ) |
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

  # Retire the removed gate-evidence pilot (#446). Remove its definitions
  # directory only while it holds exactly what install-t3code-workflows
  # published: the 0:555 directory with only `definitions` (0:555, regular
  # 0:444 .ts files) and the receipt `sha256` (0:444) that matches them.
  retireWorkflows = shell.writeShellApplication {
    name = "retire-t3code-workflows";
    text = ''
      retired=${lib.escapeShellArg "${directory}/nix-config-workflows"}
      definitions="$retired/definitions"
      receipt="$retired/sha256"
      if [[ ! -e "$retired" && ! -L "$retired" ]]; then exit 0; fi
      refuse() {
        echo "Refusing to remove an unmanaged T3 workflow directory: $retired" >&2
        exit 1
      }
      mode() { /usr/bin/stat -f '%u:%Lp' "$1"; }
      if [[ -L "$retired" || ! -d "$retired" || $(mode "$retired") != 0:555 ||
            -L "$definitions" || ! -d "$definitions" || $(mode "$definitions") != 0:555 ||
            -L "$receipt" || ! -f "$receipt" || ! -s "$receipt" || $(mode "$receipt") != 0:444 ]]; then
        refuse
      fi
      shopt -s dotglob nullglob
      members=("$retired"/*)
      if (( ''${#members[@]} != 2 )); then refuse; fi
      for file in "$definitions"/*; do
        if [[ "$file" != *.ts || -L "$file" || ! -f "$file" || $(mode "$file") != 0:444 ]]; then refuse; fi
      done
      actual=$(${config.nix.package}/bin/nix-hash --type sha256 "$definitions")
      if [[ -z "$actual" || "$actual" != "$(<"$receipt")" ]]; then refuse; fi
      /bin/chmod -R u+w "$retired"
      /bin/rm -r "$retired"
    '';
  };
in
{
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    echo "installing the T3 Code machine policy..."
    ${lib.getExe installPolicy}
  '';
  # postActivation runs after Home Manager, which first turns Workflows off
  # and unlinks ~/.t3/workflows (modules/home/ai/default.nix). A failed
  # activation before this point leaves the definitions in place.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    ${lib.getExe retireWorkflows}
  '';
}
