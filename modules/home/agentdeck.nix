{
  config,
  lib,
  pkgs,
  ...
}:
let
  daemon = import ./agentdeck-package.nix { inherit lib pkgs; };
  pin = (lib.importJSON ./agentdeck-pin.json).plugin;
  pluginDirectory = "${lib.removeSuffix ".streamDeckPlugin" pin.asset}.sdPlugin";
  plugin = pkgs.stdenvNoCC.mkDerivation {
    pname = "agentdeck-streamdeck-plugin";
    version = lib.removePrefix "streamdeck-v" pin.tag;
    src = pkgs.fetchurl {
      name = "${pin.asset}.zip";
      url = "https://github.com/puritysb/AgentDeck/releases/download/${pin.tag}/${pin.asset}";
      inherit (pin) hash;
    };
    nativeBuildInputs = [ pkgs.unzip ];
    sourceRoot = pluginDirectory;
    dontConfigure = true;
    dontBuild = true;
    dontFixup = true;
    # The deck's bottom row shows only the weekly Claude and Codex limits, not
    # the 5-hour ones (the owner's choice, 2026-12-01). AgentDeck has no setting
    # for this: session-slot-manager.ts `allUsageGauges` seats every window it
    # knows. --replace-fail stops the build if a release moves this code.
    #
    # The plugin also exits when OpenDeck's connection closes. Elgato's app
    # kills its plugins, so the Elgato SDK never handles that close; OpenDeck
    # 2.14.3 ties plugin lifetime to its own only on Linux
    # (plugins/mod.rs attach_parent_death_signal, cfg linux), so on macOS each
    # quit of OpenDeck left this Node process running, still connected to the
    # daemon (two found on 2026-12-01, parent pid 1).
    installPhase = ''
      runHook preInstall
      substituteInPlace bin/plugin.js \
        --replace-fail 'webSocket.onmessage = (ev) => this.tryEmit(ev);' \
          'webSocket.onmessage = (ev) => this.tryEmit(ev); webSocket.onclose = () => process.exit(0);' \
        --replace-fail 'if (this._fiveHourKnown) {' 'if (false) {' \
        --replace-fail \
          'for (const w of this._codexLunaReserve || this._codexCredits ? [] : codexWindows) {' \
          'for (const w of this._codexLunaReserve || this._codexCredits ? [] : codexWindows.filter((w) => usageWindowKind(w.windowMinutes) === "7d")) {'
      mkdir -p "$out"
      cp -R . "$out/"
      runHook postInstall
    '';
  };
  # OpenDeck 2.14.3 ignores a plugin's bundled profiles (its manifest parser has
  # no `Profiles`), so the layout AgentDeck ships for 15-key decks
  # (agentdeck-sd.streamDeckProfile: a session slot on every key, no settings)
  # is built here in OpenDeck's profile format (store/simplified_profile.rs).
  # OpenDeck reads a stored action with the manifest's field names and defaults
  # (shared.rs `Action`, `ActionState`), so each key carries the manifest's
  # session-slot action with OpenDeck's two path rules applied: paths relative
  # to its configuration directory, and icons resolved as its `convert_icon`
  # does (.svg, else @2x.png, else .png).
  sessionLayout =
    pkgs.runCommand "agentdeck-opendeck-layout.json" { nativeBuildInputs = [ pkgs.jq ]; }
      ''
        (cd ${plugin} && find . -type f) | sed 's|^\./||' | jq -R . | jq -s . > files.json
        jq --slurpfile files files.json --arg root "plugins/${pluginDirectory}" \
          --arg plugin ${pluginDirectory} --arg uuid bound.serendipity.agentdeck.session-slot '
          def icon($p): $files[0] as $f
            | $root + "/" + (if ($f | any(. == $p + ".svg")) then $p + ".svg"
              elif ($f | any(. == $p + "@2x.png")) then $p + "@2x.png" else $p + ".png" end);
          .PropertyInspectorPath as $pluginInspector
          | [.Actions[] | select(.UUID == $uuid)] as [$slot]
          | ($slot + {
              plugin: $plugin,
              Icon: icon($slot.Icon),
              PropertyInspectorPath: ($root + "/" + ($slot.PropertyInspectorPath // $pluginInspector)),
              States: [$slot.States[] | . + {Image: icon(.Image)}]
            }) as $action
          | {
              keys: [range(15) | {action: $action, context: "Keypad.\(.).0", states: $action.States,
                current_state: 0, settings: {}, children: null}],
              sliders: [],
              infobars: []
            }' ${plugin}/manifest.json > $out
      '';
  openDeckDirectory = "${config.home.homeDirectory}/Library/Application Support/opendeck";
  daemonLog = "${config.home.homeDirectory}/Library/Logs/agentdeck.log";
  pluginTarget = "${openDeckDirectory}/plugins/${pluginDirectory}";
  ownerMarker = ".nix-config-managed";
in
{
  # The daemon reads each session's project directory, here on an external
  # volume, so macOS asks once whether "node" may access a removable volume.
  # The grant is recorded against node's store path (tccd, 2026-12-01 10:42:57:
  # kTCCServiceSystemPolicyRemovableVolumes, identifier_type=Path, authValue=2),
  # so a nodejs update asks again. Until it is answered the daemon waits in
  # open(), and macOS shows these prompts one at a time: with another app's
  # prompt unanswered, the daemon hung for hours behind it.
  launchd.agents.agentdeck = {
    enable = true;
    config = {
      ProgramArguments = [
        "${pkgs.nodejs_24}/bin/node"
        "${daemon}/lib/agentdeck/dist/cli.js"
        "daemon"
        "start"
        "--foreground"
        "--loopback"
        "--local"
        "--no-build"
      ];
      RunAtLoad = true;
      KeepAlive.SuccessfulExit = false;
      Umask = 63;
      StandardOutPath = daemonLog;
      StandardErrorPath = daemonLog;
      EnvironmentVariables = {
        PATH = "${lib.makeBinPath [ pkgs.git ]}:/usr/bin:/bin:/usr/sbin";
        AGENTDECK_CLAUDE_USAGE_RECOVERY = "0";
        AGENTDECK_OBSERVED_APPROVAL = "0";
        AGENTDECK_ASK_GATE = "0";
      };
    };
  };

  home.activation.checkAgentDeckPlugin = lib.hm.dag.entryBefore [ "writeBoundary" ] ''
    agentDeckPlugin=${lib.escapeShellArg pluginTarget}
    if [[ -L "$agentDeckPlugin" || ( -e "$agentDeckPlugin" && ! -f "$agentDeckPlugin/${ownerMarker}" ) ]]; then
      printf 'AgentDeck plugin already exists at an unmanaged path: %s\n' "$agentDeckPlugin" >&2
      exit 1
    fi
  '';

  # The SDK writes cwd()/logs. OpenDeck's plugins/webserver.rs rejects
  # property inspector files whose real paths leave its configuration directory.
  # Copy the release files into place. OpenDeck restarts the plugin only when it
  # starts itself, so a change here restarts OpenDeck below.
  home.activation.installAgentDeckPlugin = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    agentDeckPlugin=${lib.escapeShellArg pluginTarget}
    agentDeckPluginChanged=0
    if [[ ! -d "$agentDeckPlugin" ]] || ! /usr/bin/diff -rq -x logs -x ${ownerMarker} \
        ${plugin} "$agentDeckPlugin" >/dev/null; then
      agentDeckPluginChanged=1
      if [[ ! -d "$agentDeckPlugin" ]]; then
        run /bin/mkdir -p "$agentDeckPlugin"
        run /usr/bin/touch "$agentDeckPlugin/${ownerMarker}"
      fi
      # Not /usr/bin/rsync: macOS ships openrsync, which execs an `rsync` from
      # PATH for its receiver, and activation's PATH has none ("exec on
      # 'rsync': No such file or directory", 2026-12-01).
      run ${lib.getExe pkgs.rsync} --recursive --perms --chmod=Du+rwx --checksum --delete-after \
        --exclude=/logs --exclude=/${ownerMarker} ${plugin}/ "$agentDeckPlugin/"
    fi
  '';

  # The deck's layout is declared here, not arranged in OpenDeck. Every 15-key
  # deck OpenDeck has seen (it writes profiles/<device>/Default.json on first
  # contact) gets the layout above as its selected Default profile. A stamp
  # records which layout was written, so a rebuild that changes nothing leaves
  # OpenDeck alone; a Default holding keys nix-config did not write stops the
  # activation rather than being overwritten. OpenDeck keeps profiles in
  # memory (store/profiles.rs caches each one after its first load), so it is
  # quit before the write and reopened after, with the standard quit Apple
  # event as in ./shottr.nix; the same restart picks up a changed plugin.
  home.activation.installAgentDeckLayout = lib.hm.dag.entryAfter [ "installAgentDeckPlugin" ] ''
    jq=${lib.getExe pkgs.jq}
    layoutStamp=${lib.escapeShellArg "${sessionLayout}"}
    pendingDecks=()
    for device in ${lib.escapeShellArg openDeckDirectory}/profiles/*/; do
      device=''${device%/}
      [[ -f "$device/Default.json" ]] || continue
      $jq -e '(.keys | length) == 15 and (.sliders | length) == 0' "$device/Default.json" >/dev/null || continue
      [[ "$(/bin/cat "$device/${ownerMarker}" 2>/dev/null)" == "$layoutStamp" ]] && continue
      if [[ ! -f "$device/${ownerMarker}" ]] && ! $jq -e 'all(.keys[]; . == null)' "$device/Default.json" >/dev/null; then
        printf 'OpenDeck profile has keys nix-config did not write: %s\n' "$device/Default.json" >&2
        exit 1
      fi
      pendingDecks+=("$device")
    done
    if (( ''${#pendingDecks[@]} > 0 || agentDeckPluginChanged )); then
      openDeckWasRunning=0
      if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
        openDeckWasRunning=1
        run /usr/bin/osascript -e 'tell application id "opendeck" to quit' || true
        for _ in {1..50}; do
          [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]] || break
          /bin/sleep 0.2
        done
        if [[ -n "$(/usr/bin/lsappinfo find bundleid=opendeck)" ]]; then
          echo "error: OpenDeck did not quit, so its layout was not written" >&2
          exit 1
        fi
      fi
      for device in "''${pendingDecks[@]}"; do
        run /usr/bin/install -m 0644 ${sessionLayout} "$device/Default.json"
        run /usr/bin/install -m 0644 ${
          pkgs.writeText "opendeck-device.json" (builtins.toJSON { selected_profile = "Default"; })
        } "$device.json"
        if [[ -z "''${DRY_RUN:-}" ]]; then printf '%s\n' "$layoutStamp" > "$device/${ownerMarker}"; fi
      done
      if (( openDeckWasRunning )); then
        run /usr/bin/open -gj ${lib.escapeShellArg "${config.home.homeDirectory}/Applications/Home Manager Apps/OpenDeck.app"}
      fi
    fi
  '';
}
