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
    // OpenDeck quit before this started: launchd has already adopted it.
    if (host === 1) process.exit(0);
    // 250 ms: T3 Code Status retries OpenDeck's socket after 500 ms, and a
    // slower check let the old process register with the restarted OpenDeck
    // first (a duplicate registration in OpenDeck.log on 2026-12-02).
    setInterval(() => {
      if (process.ppid !== host) process.exit(0);
    }, 250).unref();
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
        ${pluginPatches.${name} or ""}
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

  # Turnkey keeps its T3 Code bearer token in its global settings, which
  # OpenDeck stores under its configuration directory. OpenDeck 2.14.3's
  # plugin web server (plugins/webserver.rs) serves any file there on
  # 127.0.0.1:57118 with `Access-Control-Allow-Origin: *`, so any web page
  # could read the token (fetched with a foreign Origin on 2026-12-01: 200,
  # the token in the body), and T3 Code accepts bearer tokens from any origin
  # (EnvironmentAuth.ts checks the origin only for cookie sessions). The
  # patch keeps the token in ~/.config/opendeck-turnkey/auth.json (0600)
  # instead, written only by activation: Turnkey reads it where it loads its
  # settings and never writes it or sends it to OpenDeck. (Turnkey saves its
  # in-memory pairing on every change, including Machine.#forgetPairing when
  # T3 Code rejects a session, which would erase a token activation has just
  # renewed.) A settings file that still holds a token counts as changed, so
  # Turnkey saves it again without one.
  #
  # Its "full" motion also fades a key waiting on you through a 15-frame
  # pulse redrawn every 100 ms (plugin.js `frameMs`, `pulseFrames`); each
  # frame is a new key image OpenDeck renders, sends to the deck and mirrors
  # in its window. The patch makes the pulse a two-state blink and the frame
  # 500 ms. Measured over 20 s on 2026-12-01, with OpenDeck's window closed:
  # full 14.7 KB/s to OpenDeck and 4.7% of a core (OpenDeck and its web
  # views), "reduced" (no pulse) 5.8 KB/s and 2.4%, this blink 3.0 KB/s and
  # 2.15%, "off" nothing and about 0.85%.
  # --replace-fail stops the build if a release moves this code.
  turnkeyAuthFile = ".config/opendeck-turnkey/auth.json";
  pluginPatches.turnkey = ''
    {
      cat <<'EOF'
    const __nixAuth = (() => {
      const fs = process.getBuiltinModule("node:fs");
      const file = process.env.HOME + "/${turnkeyAuthFile}";
      return {
        read(fallback) {
          try { return JSON.parse(fs.readFileSync(file, "utf8")); } catch { return fallback; }
        },
      };
    })();
    EOF
      cat bin/plugin.js
    } > bin/plugin.js.new
    mv bin/plugin.js.new bin/plugin.js
    substituteInPlace bin/plugin.js \
      --replace-fail 'return t}(t.auth),this.#gt=function(e){' \
        'return t}(__nixAuth.read(t.auth)),this.#gt=function(e){' \
      --replace-fail 'JSON.stringify(e.auth??{})!==JSON.stringify(this.#mt)' \
        'JSON.stringify(e.auth??{})!=="{}"' \
      --replace-fail 'return wt.settings.setGlobalSettings({...t,auth:this.#mt,' \
        'return wt.settings.setGlobalSettings({...t,auth:{},' \
      --replace-fail 'frameMs:{full:100,reduced:250}' 'frameMs:{full:500,reduced:250}' \
      --replace-fail \
        'const i=Math.floor(t/At.frameMs.full)%At.pulseFrames/At.pulseFrames,n=1/3,s=i<n?_t(i/n):1-_t((i-n)/(1-n))' \
        'const s=Math.floor(t/At.frameMs.full)%2'
  '';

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
  turnkeyAuth = "${home}/${turnkeyAuthFile}";
  # The T3 Code session each managed token belongs to, so a rebuild can tell
  # whether that exact session was revoked.
  statusSession = "${home}/.config/opendeck-t3-code-status/session-id";
  turnkeySession = "${home}/.config/opendeck-turnkey/session-id";
  turnkeyScopes = [
    "orchestration:read"
    "orchestration:operate"
    "diagnostics:read"
    "source-control:write"
  ];
  # Turnkey's global settings that nix-config owns, merged into its settings
  # file beside whatever Turnkey keeps there. "full" keeps the blink for a
  # thread waiting on you, at the patched two frames a second above; the
  # owner chose it over "off" (still keys) and "reduced" (no blink).
  turnkeyGlobals = {
    motion = "full";
  };
in
{
  home.activation.installOpenDeckDeck =
    lib.hm.dag.entryAfter
      [
        "writeBoundary"
        "copyApps"
      ]
      ''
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

        # The layout's content, not its store path: a nixpkgs update rebuilds
        # the same bytes at a new path, and that must not restart OpenDeck.
        layoutStamp=$(/usr/bin/shasum -a 256 ${layout} | /usr/bin/cut -d " " -f 1)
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
        # A connected MK.2 OpenDeck has not seen yet: OpenDeck names a deck
        # sd-<USB serial> (elgato.rs) and writes an empty Default profile on
        # first contact, which a login does not follow with a rebuild. Seeding
        # the profile first means the deck comes up with its keys. Vendor 4057
        # is Elgato; products 128 and 165 are the two MK.2 revisions.
        while read -r serial; do
          device="$openDeckDirectory/profiles/sd-$serial"
          [[ -e "$device/Default.json" ]] && continue
          pendingDecks+=("$device")
          changed+=("layout sd-$serial (new deck)")
        done < <(/usr/sbin/ioreg -p IOUSB -l -w0 | /usr/bin/awk -F' = ' '
          /\+-o / { v = ""; p = ""; s = "" }
          /"idVendor" = / { v = $2 }
          /"idProduct" = / { p = $2 }
          /"USB Serial Number" = / { s = $2; gsub(/"/, "", s) }
          v == 4057 && (p == 128 || p == 165) && s != "" { print s; v = "" }')

        expiresAt() { ${jq} -r "$1" "$2" 2>/dev/null || echo 0; }
        statusToken=0
        turnkeyToken=0
        # A token still in OpenDeck's served settings file has been readable by
        # any web page, so it is replaced rather than moved.
        turnkeyExposed=0
        ${jq} -e '(.auth // {}) != {}' ${lib.escapeShellArg turnkeySettings} >/dev/null 2>&1 && turnkeyExposed=1
        if [[ -x "$t3" ]]; then
          (( $(expiresAt '[.[] | select(.origin == "${t3Origin}") | .expiresAt] | max // 0' ${lib.escapeShellArg statusConnections}) < renewBefore )) && statusToken=1
          (( $(expiresAt '.["${t3Origin}"].expiresAt // 0' ${lib.escapeShellArg turnkeyAuth}) < renewBefore || turnkeyExposed )) && turnkeyToken=1
          # A session revoked in T3 Code (its "Revoke others") is gone from
          # its session list before the token expires. When the list cannot
          # be read, nothing is renewed on its account.
          if sessions=$("$t3" auth session list --json 2>/dev/null); then
            hasSession() { printf '%s' "$sessions" | ${jq} -e --arg id "$(/bin/cat "$1" 2>/dev/null)" 'any(.[]; .sessionId == $id)' >/dev/null; }
            hasSession ${lib.escapeShellArg statusSession} || statusToken=1
            hasSession ${lib.escapeShellArg turnkeySession} || turnkeyToken=1
          fi
          (( statusToken )) && changed+=("T3 Code Status token")
          (( turnkeyToken )) && changed+=("Turnkey token")
        else
          echo "warning: T3 Code's t3 command is missing ($t3); open T3 Code once, then rebuild, to sign the Stream Deck plugins in" >&2
        fi
        turnkeyGlobals=${lib.escapeShellArg (builtins.toJSON turnkeyGlobals)}
        turnkeyGlobalsChanged=0
        if (( turnkeyExposed )) || ! ${jq} -e --argjson want "$turnkeyGlobals" '. as $s | $want | to_entries | all(.value == $s[.key])' \
            ${lib.escapeShellArg turnkeySettings} >/dev/null 2>&1; then
          turnkeyGlobalsChanged=1
          changed+=("Turnkey settings")
        fi
        # Home Manager replaces the app bundle on a version change, but a running
        # OpenDeck keeps executing the old one, so a new version restarts it.
        appVersion=$(/usr/bin/defaults read ${lib.escapeShellArg "${openDeckApp}/Contents/Info"} CFBundleShortVersionString 2>/dev/null || true)
        appStamp="$openDeckDirectory/.nix-config-app-version"
        if [[ -f "$appStamp" && "$(/bin/cat "$appStamp")" != "$appVersion" ]]; then
          changed+=("OpenDeck $appVersion")
        fi
        # Set before activation quits a running OpenDeck and cleared once it is
        # running again, so a failed quit or relaunch is retried by the next
        # rebuild, and replaced sessions are not revoked while a plugin that
        # holds their tokens may still run.
        reloadPending="$openDeckDirectory/.nix-config-reload-pending"
        reloadWasPending=0
        [[ -f "$reloadPending" ]] && { reloadWasPending=1; changed+=("pending plugin reload"); }

        if (( ''${#changed[@]} > 0 )); then
          printf 'OpenDeck: %s\n' "''${changed[@]}"

          # Tokens first, while OpenDeck still runs: both files live outside
          # OpenDeck, and the plugins read them when OpenDeck restarts below.
          # A T3 Code failure here therefore stops activation with the deck
          # still up.
          if [[ -z "''${DRY_RUN:-}" ]] && (( statusToken || turnkeyToken )); then
            environmentId=$(/bin/cat "$HOME/.t3/userdata/environment-id")
            # The token reaches jq on stdin, never in an argument list. The
            # issued session ID goes to $2.next; commitSession records it only
            # after the token file is in place, and queues the session it
            # replaces in $1.previous. That one is revoked only once OpenDeck
            # has restarted onto the new token (below), so no running plugin
            # sees its session rejected mid-renewal.
            issue() {
              local issued
              issued=$("$t3" auth session issue --ttl 365d --label "$1" --json "''${@:3}") || return 1
              printf '%s' "$issued" | ${jq} -r .sessionId > "$2.next"
              printf '%s' "$issued"
            }
            commitSession() {
              [[ -f "$1" ]] && /bin/cat "$1" >> "$1.previous"
              /bin/mv "$1.next" "$1"
            }
            expiresMs='((.expiresAt | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) * 1000)'
            (
              umask 077
              if (( statusToken )); then
                /bin/mkdir -p "$(/usr/bin/dirname ${lib.escapeShellArg statusConnections})"
                [[ -f ${lib.escapeShellArg statusConnections} ]] || echo '[]' > ${lib.escapeShellArg statusConnections}
                # Only this Mac's entry is nix-config's (the plugin rejects two
                # entries for one environment); other machines' connections stay.
                issue "OpenDeck T3 Code Status" ${lib.escapeShellArg statusSession} --scope orchestration:read \
                  | ${jq} --arg environmentId "$environmentId" --slurpfile old ${lib.escapeShellArg statusConnections} \
                      "[\$old[0][] | select(.environmentId != \$environmentId)] + [{
                        environmentId: \$environmentId, label: \"This Mac\", origin: \"${t3Origin}\", token: .token,
                        expiresAt: $expiresMs, allowHttp: true
                      }]" > ${lib.escapeShellArg statusConnections}.new
                /bin/mv ${lib.escapeShellArg statusConnections}.new ${lib.escapeShellArg statusConnections}
                commitSession ${lib.escapeShellArg statusSession}
              fi
              if (( turnkeyToken )); then
                /bin/mkdir -p "$(/usr/bin/dirname ${lib.escapeShellArg turnkeyAuth})"
                [[ -f ${lib.escapeShellArg turnkeyAuth} ]] || echo '{}' > ${lib.escapeShellArg turnkeyAuth}
                issue Turnkey ${lib.escapeShellArg turnkeySession} ${
                  lib.concatMapStringsSep " " (scope: "--scope ${scope}") turnkeyScopes
                } \
                  | ${jq} --arg environmentId "$environmentId" --slurpfile old ${lib.escapeShellArg turnkeyAuth} \
                      "\$old[0] + {\"${t3Origin}\": {
                        token: .token, scopes: .scopes, label: \"This Mac\", environmentId: \$environmentId,
                        expiresAt: $expiresMs
                      }}" > ${lib.escapeShellArg turnkeyAuth}.new
                /bin/mv ${lib.escapeShellArg turnkeyAuth}.new ${lib.escapeShellArg turnkeyAuth}
                commitSession ${lib.escapeShellArg turnkeySession}
              fi
            )
          fi

          # A pending reload means an earlier activation quit OpenDeck and
          # may not have reopened it, so this one reopens it either way.
          openDeckWasRunning=0
          (( reloadWasPending )) && openDeckWasRunning=1
          if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
            openDeckWasRunning=1
            if [[ -z "''${DRY_RUN:-}" ]]; then /usr/bin/touch "$reloadPending"; fi
            run /usr/bin/osascript -e 'tell application id "opendeck" to quit' || true
            if [[ -z "''${DRY_RUN:-}" ]]; then
              for _ in {1..50}; do
                [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]] || break
                /bin/sleep 0.2
              done
              if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
                echo "error: OpenDeck did not quit, so its plugins and layout were not updated" >&2
                exit 1
              fi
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

          if [[ -z "''${DRY_RUN:-}" ]] && (( turnkeyGlobalsChanged )); then
            (
              umask 077
              /bin/mkdir -p "$openDeckDirectory/settings"
              [[ -f ${lib.escapeShellArg turnkeySettings} ]] || echo '{}' > ${lib.escapeShellArg turnkeySettings}
              ${jq} --argjson want "$turnkeyGlobals" '. + $want | del(.auth)' ${lib.escapeShellArg turnkeySettings} \
                > ${lib.escapeShellArg turnkeySettings}.new
              /bin/mv ${lib.escapeShellArg turnkeySettings}.new ${lib.escapeShellArg turnkeySettings}
            )
          fi

          for device in "''${pendingDecks[@]}"; do
            run /bin/mkdir -p "$device"
            run /usr/bin/install -m 0644 ${layout} "$device/Default.json"
            run /usr/bin/install -m 0644 ${
              pkgs.writeText "opendeck-device.json" (builtins.toJSON { selected_profile = "Default"; })
            } "$device.json"
            if [[ -z "''${DRY_RUN:-}" ]]; then printf '%s\n' "$layoutStamp" > "$device/${ownerMarker}"; fi
          done

          if (( openDeckWasRunning )); then
            run /usr/bin/open -gj ${lib.escapeShellArg openDeckApp}
            if [[ -z "''${DRY_RUN:-}" ]]; then
              for _ in {1..50}; do
                [[ -z "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]] || break
                /bin/sleep 0.2
              done
              if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
                /bin/rm -f "$reloadPending"
              else
                echo "warning: OpenDeck did not start; the next rebuild reopens it" >&2
              fi
            fi
          fi
        fi
        # Sessions replaced by a renewal, revoked now that no plugin process
        # still holds their tokens.
        if [[ -z "''${DRY_RUN:-}" && ! -f "$reloadPending" ]]; then
          for previous in ${lib.escapeShellArg statusSession}.previous ${lib.escapeShellArg turnkeySession}.previous; do
            [[ -f "$previous" ]] || continue
            while read -r id; do
              [[ -n "$id" ]] && { "$t3" auth session revoke "$id" >/dev/null 2>&1 || true; }
            done < "$previous"
            /bin/rm -f "$previous"
          done
        fi
        # First install (no version recorded yet): the login item may have run
        # before the app was copied in, so start OpenDeck here. Later
        # rebuilds leave a deliberately quit OpenDeck alone.
        if [[ ! -f "$appStamp" && -z "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
          run /usr/bin/open -gj ${lib.escapeShellArg openDeckApp}
        fi
        if [[ -z "''${DRY_RUN:-}" && -n "$appVersion" ]]; then printf '%s\n' "$appVersion" > "$appStamp"; fi
      '';
}
