# The Stream Deck's plugins, key layout and T3 Code access, all declared here so
# nothing is set up in OpenDeck's window (#323). Two T3 Code plugins drive it:
# T3 Code Status (read-only counters) and Turnkey (thread and agent controls).
# Both talk to the local T3 Code server over its orchestration protocol 2.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  pins = lib.importJSON ./opendeck-plugins-pin.json;
  home = config.home.homeDirectory;
  openDeckDirectory = "${home}/Library/Application Support/opendeck";
  openDeckApp = "${home}/Applications/Home Manager Apps/OpenDeck.app";
  ownerMarker = ".nix-config-managed";
  jq = lib.getExe pkgs.jq;

  # OpenDeck 2.14.3 stops plugin processes when it quits only on Linux and
  # Windows (plugins/mod.rs attach_parent_death_signal is cfg linux;
  # main.rs deactivate_plugins is cfg windows), and neither the Elgato SDK
  # (Turnkey) nor T3 Code Status exits when OpenDeck's socket closes. Every
  # OpenDeck quit therefore left each Node plugin running with its T3 Code
  # connection open (AgentDeck's plugin: three found on 2026-12-01, parent
  # pid 1). This entry point runs the plugin and exits once its parent is no
  # longer the OpenDeck that started it.
  hostWatch = codeFile: ''
    const host = process.ppid;
    setInterval(() => {
      if (process.ppid !== host) process.exit(0);
    }, 2000).unref();
    await import(new URL("./${codeFile}", import.meta.url));
  '';

  plugin =
    name:
    let
      pin = pins.${name};
    in
    pkgs.stdenvNoCC.mkDerivation {
      pname = "opendeck-plugin-${name}";
      version = lib.removePrefix "v" pin.tag;
      src = pkgs.fetchurl {
        name = "${name}.zip";
        url = "https://github.com/${pin.repo}/releases/download/${pin.tag}/${pin.asset}";
        inherit (pin) hash;
      };
      nativeBuildInputs = [
        pkgs.unzip
        pkgs.jq
      ];
      sourceRoot = pin.directory;
      dontConfigure = true;
      dontBuild = true;
      dontFixup = true;
      installPhase = ''
        runHook preInstall
        codePath=$(jq -er '.CodePathMac // .CodePath' manifest.json)
        case "$codePath" in
          *.js | *.cjs | *.mjs) ;;
          *) echo "expected a Node plugin, got CodePath $codePath" >&2; exit 1 ;;
        esac
        watch="$(dirname "$codePath")/opendeck-host-watch.mjs"
        cat > "$watch" <<'EOF'
        ${hostWatch "@codeFile@"}
        EOF
        substituteInPlace "$watch" --replace-fail @codeFile@ "$(basename "$codePath")"
        # ApplicationsToMonitor goes too. While any plugin declares one,
        # OpenDeck 2.14.3 refreshes every process on the Mac each 500 ms
        # (application_watcher.rs, sysinfo ProcessesToUpdate::All) and
        # matches them by exact process name. Turnkey declares the bundle id
        # com.t3tools.t3code for mac, which no process is named (the app runs
        # as "T3 Code (Beta)"), so the scan never matched and only cost CPU.
        jq --arg watch "$watch" '.CodePath = $watch | del(.CodePathMac, .CodePaths, .ApplicationsToMonitor)' \
          manifest.json > manifest.json.new
        mv manifest.json.new manifest.json
        mkdir -p "$out"
        cp -R . "$out/"
        runHook postInstall
      '';
    };

  plugins = lib.genAttrs (builtins.attrNames pins) plugin;
  directoryOf = name: pins.${name}.directory;

  # The 15 keys of the Stream Deck MK.2, row by row. Turnkey's ready-made
  # profiles are .streamDeckProfile files, which OpenDeck does not install.
  status = displayMode: {
    plugin = "t3-code-status";
    action = "com.beastyrabbit.t3-code-status.overview";
    settings = {
      inherit displayMode;
      theme = "counter";
      settingsVersion = 2;
    };
  };
  turnkey = action: settings: {
    plugin = "turnkey";
    action = "com.alejandrom2.turnkey.${action}";
    inherit settings;
  };
  keys = [
    # Monitoring: counts across every open T3 Code thread.
    (status "working")
    (status "needs")
    (status "plan")
    (turnkey "activity" { filter = "unread"; })
    (status "failed")
    # Navigation and agent settings.
    {
      plugin = "t3-code-status";
      action = "com.beastyrabbit.t3-code-status.overview-tile";
      settings = {
        theme = "counter";
        settingsVersion = 2;
      };
    }
    (turnkey "activity" { filter = "attention"; })
    (turnkey "new" { })
    (turnkey "model" { })
    (turnkey "effort" { })
    # Continue, plan mode, and the weekly limits.
    (turnkey "send" { template = "continue"; })
    (turnkey "plan" { })
    (turnkey "limits" {
      provider = "codex";
      window = "weekly";
    })
    (turnkey "limits" {
      provider = "claudeAgent";
      window = "weekly";
    })
    # Empty: T3 Code reads Gemini limits only through a CLIProxyAPI usage
    # source (apps/server/src/usage/UsageLimitSources.ts), and there is no
    # Antigravity account yet.
    null
  ];

  # Built in OpenDeck's profile format (store/simplified_profile.rs). OpenDeck
  # reads a stored action with the manifest's field names and defaults
  # (shared.rs `Action`, `ActionState`), so each key carries its manifest
  # action with OpenDeck's two path rules applied: paths relative to its
  # configuration directory, and icons resolved as its `convert_icon` does
  # (.svg, else @2x.png, else .png).
  layout =
    pkgs.runCommand "opendeck-layout.json"
      {
        nativeBuildInputs = [ pkgs.jq ];
        keys = builtins.toJSON (
          map (key: if key == null then null else key // { plugin = directoryOf key.plugin; }) keys
        );
        passAsFile = [ "keys" ];
      }
      ''
        echo '{}' > plugins.json
        ${lib.concatMapStrings (name: ''
          (cd ${plugins.${name}} && find . -type f) | sed 's|^\./||' | jq -R . | jq -s . > files.json
          jq --arg dir ${directoryOf name} --slurpfile files files.json \
            --slurpfile manifest ${plugins.${name}}/manifest.json \
            '.[$dir] = { files: $files[0], manifest: $manifest[0] }' plugins.json > plugins.json.new
          mv plugins.json.new plugins.json
        '') (builtins.attrNames plugins)}
        jq -n --slurpfile all plugins.json --slurpfile keys "$keysPath" '
          def icon($root; $files; $p): $root + "/" + (
            if ($files | any(. == $p + ".svg")) then $p + ".svg"
            elif ($files | any(. == $p + "@2x.png")) then $p + "@2x.png"
            else $p + ".png" end);
          if ($keys[0] | length) != 15 then error("the MK.2 has 15 keys") else . end
          | {
              keys: [$keys[0] | to_entries[] | .key as $position | .value as $key
                | if $key == null then null else ($all[0][$key.plugin] as $plugin
                | ("plugins/" + $key.plugin) as $root
                | [$plugin.manifest.Actions[] | select(.UUID == $key.action)] as $found
                | if ($found | length) != 1 then error("no action " + $key.action) else . end
                | $found[0] as $manifestAction
                | (($manifestAction.PropertyInspectorPath // $plugin.manifest.PropertyInspectorPath) as $inspector
                  | $manifestAction + {
                      plugin: $key.plugin,
                      Icon: icon($root; $plugin.files; $manifestAction.Icon),
                      PropertyInspectorPath: (if $inspector then $root + "/" + $inspector else "" end),
                      States: [$manifestAction.States[] | . + {
                        Image: icon($root; $plugin.files;
                          if .Image == null or .Image == "actionDefaultImage" then $manifestAction.Icon else .Image end)
                      }]
                    }) as $action
                | { action: $action, context: "Keypad.\($position).0", states: $action.States,
                    current_state: 0, settings: $key.settings, children: null }) end],
              sliders: [],
              infobars: []
            }' > $out
      '';

  # Both plugins sign in to T3 Code with a bearer token that this activation
  # mints with T3 Code's own CLI (`t3 auth session issue`, apps/server/src/cli/
  # auth.ts) and writes where each plugin reads it, so nothing is paired by
  # hand. Tokens never enter the Nix store. They last a year and are reissued
  # when fewer than 30 days remain; neither plugin renews its own.
  # T3 Code Status needs only orchestration:read (t3-live-client.ts rejects
  # any other scope set); Turnkey asks for these four on every pairing
  # (core/t3/pairing.ts REQUESTED_SCOPES). The desktop app serves on 3773 by
  # default (apps/desktop/src/app/DesktopApp.ts).
  t3Origin = "http://127.0.0.1:3773";
  statusConnections = "${home}/.config/opendeck-t3-code-status/connections.json";
  turnkeySettings = "${openDeckDirectory}/settings/${directoryOf "turnkey"}.json";
  turnkeyScopes = [
    "orchestration:read"
    "orchestration:operate"
    "diagnostics:read"
    "source-control:write"
  ];
  # Turnkey's global settings that nix-config owns, merged into the file that
  # also holds its token. `motion` defaults to "full", which redraws every
  # running, waiting, finished or failed thread's key ten times a second
  # (plugin.js `frameMs: {full: 100, reduced: 250}`): measured 2026-12-01 as
  # 14 KB/s of images sent to OpenDeck with nothing changing. "off" draws
  # each state once.
  turnkeyGlobals = {
    motion = "off";
  };
in
{
  home.activation.installOpenDeckDeck = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    openDeckDirectory=${lib.escapeShellArg openDeckDirectory}
    t3=${lib.escapeShellArg "${home}/.t3/bin/t3"}
    now=$(/bin/date +%s)
    renewBefore=$(( (now + 30 * 86400) * 1000 ))
    changed=()

    declaredPlugins=(${
      lib.concatMapStringsSep " " (name: lib.escapeShellArg (directoryOf name)) (
        builtins.attrNames plugins
      )
    })
    ${lib.concatMapStrings (name: ''
      target="$openDeckDirectory/plugins/${directoryOf name}"
      if [[ -L "$target" || ( -e "$target" && ! -f "$target/${ownerMarker}" ) ]]; then
        printf 'OpenDeck plugin already exists at an unmanaged path: %s\n' "$target" >&2
        exit 1
      fi
      if [[ ! -d "$target" ]] || ! /usr/bin/diff -rq -x logs -x ${ownerMarker} ${plugins.${name}} "$target" >/dev/null; then
        changed+=("plugin ${name}")
      fi
    '') (builtins.attrNames plugins)}
    # A plugin nix-config installed earlier but no longer declares.
    for target in "$openDeckDirectory"/plugins/*/; do
      target=''${target%/}
      [[ -f "$target/${ownerMarker}" ]] || continue
      declared=0
      for name in "''${declaredPlugins[@]}"; do [[ "''${target##*/}" == "$name" ]] && declared=1; done
      (( declared )) || changed+=("retired plugin ''${target##*/}")
    done

    layoutStamp=${lib.escapeShellArg "${layout}"}
    pendingDecks=()
    for device in "$openDeckDirectory"/profiles/*/; do
      device=''${device%/}
      [[ -f "$device/Default.json" ]] || continue
      ${jq} -e '(.keys | length) == 15 and (.sliders | length) == 0' "$device/Default.json" >/dev/null || continue
      [[ "$(/bin/cat "$device/${ownerMarker}" 2>/dev/null)" == "$layoutStamp" ]] && continue
      if [[ ! -f "$device/${ownerMarker}" ]] && ! ${jq} -e 'all(.keys[]; . == null)' "$device/Default.json" >/dev/null; then
        printf 'OpenDeck profile has keys nix-config did not write: %s\n' "$device/Default.json" >&2
        exit 1
      fi
      pendingDecks+=("$device")
      changed+=("layout ''${device##*/}")
    done

    expiresAt() { ${jq} -r "$1" "$2" 2>/dev/null || echo 0; }
    statusToken=0
    turnkeyToken=0
    if [[ -x "$t3" ]]; then
      (( $(expiresAt '[.[] | select(.origin == "${t3Origin}") | .expiresAt] | max // 0' ${lib.escapeShellArg statusConnections}) < renewBefore )) && statusToken=1
      (( $(expiresAt '.auth["${t3Origin}"].expiresAt // 0' ${lib.escapeShellArg turnkeySettings}) < renewBefore )) && turnkeyToken=1
      (( statusToken )) && changed+=("T3 Code Status token")
      (( turnkeyToken )) && changed+=("Turnkey token")
    else
      echo "warning: T3 Code's t3 command is missing ($t3); open T3 Code once, then rebuild, to sign the Stream Deck plugins in" >&2
    fi
    turnkeyGlobals=${lib.escapeShellArg (builtins.toJSON turnkeyGlobals)}
    turnkeyGlobalsChanged=0
    if ! ${jq} -e --argjson want "$turnkeyGlobals" '. as $s | $want | to_entries | all(.value == $s[.key])' \
        ${lib.escapeShellArg turnkeySettings} >/dev/null 2>&1; then
      turnkeyGlobalsChanged=1
      changed+=("Turnkey settings")
    fi

    if (( ''${#changed[@]} > 0 )); then
      printf 'OpenDeck: %s\n' "''${changed[@]}"
      openDeckWasRunning=0
      if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
        openDeckWasRunning=1
        run /usr/bin/osascript -e 'tell application id "opendeck" to quit' || true
        for _ in {1..50}; do
          [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]] || break
          /bin/sleep 0.2
        done
        if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
          echo "error: OpenDeck did not quit, so its plugins and layout were not updated" >&2
          exit 1
        fi
      fi

      ${lib.concatMapStrings (name: ''
        target="$openDeckDirectory/plugins/${directoryOf name}"
        run /bin/mkdir -p "$target"
        run /usr/bin/touch "$target/${ownerMarker}"
        # Not /usr/bin/rsync: macOS ships openrsync, which execs an `rsync`
        # from PATH for its receiver, and activation's PATH has none.
        run ${lib.getExe pkgs.rsync} --recursive --perms --chmod=Du+rwx --checksum --delete-after \
          --exclude=/logs --exclude=/${ownerMarker} ${plugins.${name}}/ "$target/"
      '') (builtins.attrNames plugins)}
      for target in "$openDeckDirectory"/plugins/*/; do
        target=''${target%/}
        [[ -f "$target/${ownerMarker}" ]] || continue
        declared=0
        for name in "''${declaredPlugins[@]}"; do [[ "''${target##*/}" == "$name" ]] && declared=1; done
        (( declared )) || run /bin/rm -rf "$target"
      done

      if [[ -z "''${DRY_RUN:-}" ]] && (( statusToken || turnkeyToken )); then
        environmentId=$(/bin/cat "$HOME/.t3/userdata/environment-id")
        issue() { "$t3" auth session issue --ttl 365d --label "$1" --json "''${@:2}"; }
        (
          umask 077
          if (( statusToken )); then
            /bin/mkdir -p "$(/usr/bin/dirname ${lib.escapeShellArg statusConnections})"
            issue "OpenDeck T3 Code Status" --scope orchestration:read \
              | ${jq} --arg environmentId "$environmentId" '[{
                  environmentId: $environmentId, label: "This Mac", origin: "${t3Origin}", token: .token,
                  expiresAt: ((.expiresAt | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) * 1000), allowHttp: true
                }]' > ${lib.escapeShellArg statusConnections}.new
            /bin/mv ${lib.escapeShellArg statusConnections}.new ${lib.escapeShellArg statusConnections}
          fi
          if (( turnkeyToken )); then
            /bin/mkdir -p "$openDeckDirectory/settings"
            [[ -f ${lib.escapeShellArg turnkeySettings} ]] || echo '{}' > ${lib.escapeShellArg turnkeySettings}
            issue Turnkey ${lib.concatMapStringsSep " " (scope: "--scope ${scope}") turnkeyScopes} \
              | ${jq} --arg environmentId "$environmentId" --slurpfile settings ${lib.escapeShellArg turnkeySettings} \
                  '. as $issued | $settings[0] | .auth["${t3Origin}"] = {
                    token: $issued.token, scopes: $issued.scopes, label: "This Mac", environmentId: $environmentId,
                    expiresAt: (($issued.expiresAt | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) * 1000)
                  }' > ${lib.escapeShellArg turnkeySettings}.new
            /bin/mv ${lib.escapeShellArg turnkeySettings}.new ${lib.escapeShellArg turnkeySettings}
          fi
        )
      fi
      if [[ -z "''${DRY_RUN:-}" ]] && (( turnkeyGlobalsChanged )); then
        (
          umask 077
          /bin/mkdir -p "$openDeckDirectory/settings"
          [[ -f ${lib.escapeShellArg turnkeySettings} ]] || echo '{}' > ${lib.escapeShellArg turnkeySettings}
          ${jq} --argjson want "$turnkeyGlobals" '. + $want' ${lib.escapeShellArg turnkeySettings} \
            > ${lib.escapeShellArg turnkeySettings}.new
          /bin/mv ${lib.escapeShellArg turnkeySettings}.new ${lib.escapeShellArg turnkeySettings}
        )
      fi

      for device in "''${pendingDecks[@]}"; do
        run /usr/bin/install -m 0644 ${layout} "$device/Default.json"
        run /usr/bin/install -m 0644 ${
          pkgs.writeText "opendeck-device.json" (builtins.toJSON { selected_profile = "Default"; })
        } "$device.json"
        if [[ -z "''${DRY_RUN:-}" ]]; then printf '%s\n' "$layoutStamp" > "$device/${ownerMarker}"; fi
      done

      if (( openDeckWasRunning )); then
        run /usr/bin/open -gj ${lib.escapeShellArg openDeckApp}
      fi
    fi
  '';
}
