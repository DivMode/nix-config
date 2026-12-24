{
  config,
  isStudio,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  newMac = import ./new-mac.nix {
    inherit
      config
      lib
      local
      pkgs
      ;
  };
  startT3Code = (local.t3Code or { }).startAtLogin or false;
  travelSettings = builtins.toJSON { localEnvironmentEnabled = false; };
  # Applications that must be running after every login, by bundle id and
  # path. Their own "Start at login" switches are SMAppService registrations,
  # which no configuration can declare, so on a new home directory they are
  # simply off: after the first restart on 2026-10-06 LinearMouse was not
  # running until it was started by hand four minutes after boot, and the
  # mouse scrolled the trackpad's way until then. On the travel Mac Raycast had
  # never been opened when its owner first pressed its hotkey (2026-12-22).
  apps = {
    "com.lujjjh.LinearMouse" = "/Applications/LinearMouse.app";
  }
  # Both hosts can open the desktop at login. Only the Studio serves ~/.t3,
  # through the app until t3-service-handoff.nix moves it to the service.
  // lib.optionalAttrs startT3Code {
    "com.t3tools.t3code" = "/Applications/T3 Code (Beta).app";
  };

  # These two each need a permission that only a person can give. On a new Mac
  # ./new-mac.nix asks for them first.
  askingApps = {
    "com.FluidApp.app" = "/Applications/FluidVoice.app";
    "cc.ffitch.shottr" = "/Applications/Shottr.app";
  };

  # Launched through LaunchServices with `open`, never by exec'ing the binary.
  # That is what makes this safe beside the application's own login item, if
  # one is ever switched on: `open` without -n hands an already running (or
  # starting) instance the request instead of starting a second process, so
  # two copies never filter the same mouse events — the failure that removed
  # the previous agent on 2026-08-13, which ran the binary directly. The
  # `lsappinfo` check skips apps that are already up, so a running app is not
  # even sent a reopen event that could bring its window forward.
  open = id: path: ''
    if [ -z "$(/usr/bin/lsappinfo find bundleid=${id})" ] && [ -d ${lib.escapeShellArg path} ]; then
      /usr/bin/open -gj ${lib.escapeShellArg path}
    fi
  '';
  startApps = shell.writeShellScript "start-login-apps" (
    lib.concatStrings (lib.mapAttrsToList open apps)
    + lib.optionalString (!isStudio) ''
      # For a new Mac (./new-mac.nix). T3 asks its question before Raycast opens, so
      # that it does not take the keyboard from Raycast.
      ${lib.optionalString startT3Code "${newMac.linkT3}/bin/link-t3"}
      ${newMac.restoreRaycast}/bin/restore-raycast
      # The setup window covers everything else, so wait until it is closed.
      new=
      while window=$(/usr/bin/pgrep -x setup-window); do
        new=1
        /usr/bin/caffeinate -w "$window"
        # During setup a window that broke opens again within a few seconds. The
        # job is gone once setup has finished.
        if /bin/launchctl print system/org.nix-config.bootstrap >/dev/null 2>&1; then
          sleep 5
        fi
      done
      if [ -n "$new" ]; then ${newMac.askPermissions}/bin/ask-permissions; fi
    ''
    + lib.concatStrings (lib.mapAttrsToList open askingApps)
    + lib.optionalString (!isStudio) ''
      # Raycast shows its restore page once, at its first start, and closes it when
      # another window is used. So it comes last.
      if [ -e "$HOME/${newMac.backups}/pending-restore" ] && [ -d /Applications/Raycast.app ]; then
        /usr/bin/open /Applications/Raycast.app
      fi
    ''
    + open "com.raycast.macos" "/Applications/Raycast.app"
  );
in
{
  # T3 Code 0.1.17 (desktop main.cjs) enables the local server unless it
  # reads a literal false. Set it before the login agent can open the app.
  # T3 owns the rest of this file and must be able to save it again.
  home.activation.t3RemoteOnly = lib.mkIf (!isStudio) (
    lib.hm.dag.entryBetween [ "setupLaunchAgents" ] [ "writeBoundary" ] ''
      (
        if [[ -v DRY_RUN ]]; then exit 0; fi
        umask 077
        for dir in "$HOME/.t3" "$HOME/.t3/userdata"; do
          if [[ -L "$dir" || ( -e "$dir" && ( ! -d "$dir" || ! -O "$dir" ) ) ]]; then
            echo "Expected a user-owned directory at $dir" >&2
            exit 1
          fi
        done
        file="$HOME/.t3/userdata/desktop-settings.json"
        if [[ -L "$file" || ( -e "$file" && ( ! -f "$file" || ! -O "$file" || ! -w "$file" ) ) ]]; then
          echo "Expected a writable user-owned T3 settings file at $file" >&2
          exit 1
        fi
        if [[ ! -e "$file" ]]; then
          # Publish complete JSON only if T3 hasn't created the file first.
          /bin/mkdir -p "$HOME/.t3/userdata"
          next=$(/usr/bin/mktemp "$file.XXXXXX")
          trap '/bin/rm -f "$next"' EXIT
          printf '%s\n' '${travelSettings}' > "$next"
          ${pkgs.coreutils}/bin/ln -T "$next" "$file"
          exit 0
        fi
        ${import ../../lib/t3-settings.nix {
          inherit pkgs;
          transform = ''
            --slurp --argjson remote '${travelSettings}' '
              if length != 1 or (.[0] | type) != "object" then
                error("Expected one JSON object in desktop-settings.json")
              else
                .[0] | select(contains($remote) | not) | . + $remote
              end
            '
          '';
        }}
      )
    ''
  );

  # Runs once at login. Not KeepAlive: if an application is quit on purpose it
  # stays quit until the next login. A rebuild reloads this agent only when its
  # plist changes, and then the check above leaves running apps alone.
  launchd.agents.start-login-apps = {
    enable = true;
    config = {
      ProgramArguments = [ "${startApps}" ];
      RunAtLoad = true;
      ProcessType = "Interactive";
    };
  };

  # Runs at login, and each time Raycast saves its weekly backup there.
  launchd.agents.share-with-new-macs = lib.mkIf isStudio {
    enable = true;
    config = {
      ProgramArguments = [ "${newMac.share}/bin/share-with-new-macs" ];
      RunAtLoad = true;
      WatchPaths = [ "${local.homeDirectory}/${newMac.backups}" ];
      ProcessType = "Background";
      StandardErrorPath = "${local.homeDirectory}/Library/Logs/share-with-new-macs.log";
    };
  };
}
