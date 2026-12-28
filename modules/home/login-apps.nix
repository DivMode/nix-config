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
  # Both hosts can open the desktop at login. The app also runs the T3 server of
  # its Mac, except on the Studio, where t3-service-handoff.nix moved it to T3's
  # background service.
  // lib.optionalAttrs startT3Code {
    "com.t3tools.t3code" = "/Applications/T3 Code (Beta).app";
  };

  # These two each need a permission that only a person can give. On a new Mac
  # ./new-mac.nix asks for them first.
  askingApps = {
    "com.FluidApp.app" = "/Applications/FluidVoice.app";
    "cc.ffitch.shottr" = "/Applications/Shottr.app";
  };

  checklist = "${local.homeDirectory}/Library/Application Support/setup-checklist";

  # The travel Mac runs T3's server inside the app, so that agents can work there.
  # That is T3's default, so only an "off" in its settings has to go, and this
  # repository wrote one until 2026-12-23. T3 reads the file when it starts and
  # writes all of it back while it runs, so it has to quit first.
  serveT3 = shell.writeShellApplication {
    name = "serve-t3";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      settings="$HOME/.t3/userdata/desktop-settings.json"
      if [[ ! -f $settings ]] || ! jq -e '.localEnvironmentEnabled == false' "$settings" > /dev/null; then
        exit 0
      fi
      running() { [[ -n $(/usr/bin/lsappinfo find bundleid=com.t3tools.t3code) ]]; }
      reopen=
      if running; then
        reopen=1
        for second in {0..89}; do
          if ! running; then break; fi
          # The same request as Quit in the menu. Unlike an Apple event it needs no
          # permission. T3 finishes starting before it quits. When that takes over ten
          # seconds, a second request ends it at once (DesktopLifecycle.ts, 0.1.17).
          if ((second % 15 == 0)); then
            /usr/bin/osascript -l JavaScript -e "ObjC.import('AppKit');
              $.NSRunningApplication.runningApplicationsWithBundleIdentifier('com.t3tools.t3code')
                .js.forEach(app => app.terminate)" > /dev/null
          fi
          sleep 1
        done
        if running; then
          echo "$(date): T3 Code did not quit, so its server stays off until the next login." >&2
          exit 1
        fi
      fi
      next=$(mktemp "$settings.XXXXXX")
      jq 'del(.localEnvironmentEnabled)' "$settings" > "$next"
      mv "$next" "$settings"
      if [[ -n $reopen ]]; then /usr/bin/open "/Applications/T3 Code (Beta).app"; fi
    '';
  };

  # Launched through LaunchServices with `open`, never by exec'ing the binary.
  # That is what makes this safe beside the application's own login item, if
  # one is ever switched on: `open` without -n hands an already running (or
  # starting) instance the request instead of starting a second process, so
  # two copies never filter the same mouse events — the failure that removed
  # the previous agent on 2026-08-13, which ran the binary directly. The
  # `lsappinfo` check skips apps that are already up, so a running app is not
  # even sent a reopen event that could bring its window forward.
  openWith = args: id: path: ''
    if [ -z "$(/usr/bin/lsappinfo find bundleid=${id})" ] && [ -d ${lib.escapeShellArg path} ]; then
      /usr/bin/open -gj ${lib.escapeShellArg path} ${args}
    fi
  '';
  open = openWith "";
  startApps = shell.writeShellScript "start-login-apps" (
    lib.optionalString (!isStudio) ''
      # Whether this is a new Mac. What comes before the questions below can take
      # minutes, and its owner may close the setup window in that time.
      new=
      if /usr/bin/pgrep -x setup-window >/dev/null; then new=1; fi
    ''
    + lib.optionalString (!isStudio && startT3Code) ''
      # T3 makes a new identity when it starts without one, so this gets at least two
      # minutes. It is done at once when T3 has one or none is saved.
      for _ in 1 2 3 4 5 6 7 8; do
        if ${newMac.restoreT3}/bin/restore-t3-identity; then break; fi
        sleep 15
      done
    ''
    + lib.optionalString (!isStudio) "${serveT3}/bin/serve-t3\n"
    + lib.concatStrings (lib.mapAttrsToList open apps)
    + ''
      # Chrome makes the Gmail app (./chrome-app-icons.nix) when it first starts, and
      # until then the Dock shows a question mark. So a new Mac starts it once, without
      # a window. --no-first-run because on a Mac without MDM Chrome would first wait
      # for an answer to its welcome question (../darwin/chrome-policy.nix).
      if [ ! -e "$HOME/Applications/Chrome Apps.localized/Gmail.app" ]; then
        ${openWith "--args --no-first-run --no-startup-window" "com.google.Chrome"
          "/Applications/Google Chrome.app"
        }
      fi
    ''
    + lib.optionalString (!isStudio) ''
      # For a new Mac (./new-mac.nix). T3 asks its question before Raycast opens, so
      # that it does not take the keyboard from Raycast.
      ${lib.optionalString startT3Code "${newMac.linkT3}/bin/link-t3"}
      ${newMac.restoreRaycast}/bin/restore-raycast
      # The setup window covers everything else, so wait until it is closed.
      while window=$(/usr/bin/pgrep -x setup-window); do
        new=1
        /usr/bin/caffeinate -w "$window"
        # During setup a window that broke opens again within a few seconds. The
        # job is gone once setup has finished.
        if /bin/launchctl print system/org.nix-config.bootstrap >/dev/null 2>&1; then
          sleep 5
        fi
      done
      if [ -n "$new" ]; then
        # First, so that the list sees and shows each answer.
        /usr/bin/touch ${lib.escapeShellArg checklist}
        ${newMac.askPermissions}/bin/ask-permissions
      fi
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
    # Nothing comes after it, because it waits for T3's server.
    + lib.optionalString (!isStudio && startT3Code) "${newMac.linkStudio}/bin/link-studio\n"
  );
in
{
  # ChatGPT installs its running helper under ~/.codex, out of sight in Finder.
  # The app it ships has the same designated requirement (codesign -dr -, Dec 2026)
  # and is there even before the first login. Leave both copies to its updater.
  home.file."Applications/ChatGPT Computer Use.app".source =
    config.lib.file.mkOutOfStoreSymlink "/Applications/ChatGPT.app/Contents/Resources/cua_node/lib/node_modules/@oai/sky/Codex Computer Use.app";

  # Runs once at login. Not KeepAlive: if an application is quit on purpose it
  # stays quit until the next login. A rebuild reloads this agent only when its
  # plist changes, and then the check above leaves running apps alone, except a T3
  # Code whose server is off.
  launchd.agents.start-login-apps = {
    enable = true;
    config = {
      ProgramArguments = [ "${startApps}" ];
      RunAtLoad = true;
      ProcessType = "Interactive";
    }
    // lib.optionalAttrs (!isStudio) {
      # The steps for a new Mac say here why one of them stopped.
      StandardErrorPath = "${local.homeDirectory}/Library/Logs/start-login-apps.log";
    };
  };

  # What is left to do on a new Mac, with a tick for each thing that is done. A job of
  # its own, so that it stays open while the one above goes on, and so that
  # ../darwin/agent-launcher.nix gives it the file access its checks need. It runs
  # while its file is there, and deletes it at the end. So it is back after a restart,
  # and creating the file opens it again.
  launchd.agents.setup-checklist = lib.mkIf (!isStudio) {
    enable = true;
    config = {
      ProgramArguments = [
        "${pkgs.callPackage ../../bootstrap/progress/package.nix { }}/bin/setup-checklist"
        checklist
      ];
      RunAtLoad = true;
      WatchPaths = [ checklist ];
      ProcessType = "Interactive";
      StandardErrorPath = "${local.homeDirectory}/Library/Logs/setup-checklist.log";
    };
  };

  # Runs at login, and when T3's server starts or stops or gets its address.
  launchd.agents.offer-link = lib.mkIf (!isStudio && startT3Code) {
    enable = true;
    config = {
      ProgramArguments = [ "${newMac.offerLink}/bin/offer-link" ];
      RunAtLoad = true;
      WatchPaths = [ "${local.homeDirectory}/.t3/userdata/server-runtime.json" ];
      ProcessType = "Background";
      StandardErrorPath = "${local.homeDirectory}/Library/Logs/offer-link.log";
    };
  };
  home.packages = lib.optional isStudio newMac.linkTravelMac;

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
