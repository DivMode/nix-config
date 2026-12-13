{
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  startT3Code = (local.t3Code or { }).startAtLogin or false;
  # Applications that must be running after every login, by bundle id and
  # path. Their own "Start at login" switches are SMAppService registrations,
  # which no configuration can declare, so on a new home directory they are
  # simply off: after the first restart on 2026-10-06 LinearMouse was not
  # running until it was started by hand four minutes after boot, and the
  # mouse scrolled the trackpad's way until then.
  apps = {
    "com.lujjjh.LinearMouse" = "/Applications/LinearMouse.app";
  }
  # T3 Code on a host other devices reach through T3 Connect (local.nix
  # `t3Code.startAtLogin`). The desktop app runs the server for ~/.t3 and
  # keeps it running with no window open on macOS (its window-all-closed
  # handler quits only off darwin, T3 Code 0.1.15), and it has no login item
  # of its own, so after a restart nothing served the host until someone
  # opened the app.
  #
  # One server per T3 home. Until t3-service-handoff.nix moves ~/.t3 to T3's
  # background service, that server is the app's; after it, the service (a
  # per-user LaunchAgent that "starts at login, stops at logout", upstream
  # docs/user/background-service.md) serves the home and the app opened here
  # is only a client (`localEnvironmentEnabled: false`), so it does not
  # compete for the ownership lock.
  // lib.optionalAttrs startT3Code {
    "com.t3tools.t3code" = "/Applications/T3 Code (Beta).app";
  };

  # Launched through LaunchServices with `open`, never by exec'ing the binary.
  # That is what makes this safe beside the application's own login item, if
  # one is ever switched on: `open` without -n hands an already running (or
  # starting) instance the request instead of starting a second process, so
  # two copies never filter the same mouse events — the failure that removed
  # the previous agent on 2026-08-13, which ran the binary directly. The
  # `lsappinfo` check skips apps that are already up, so a running app is not
  # even sent a reopen event that could bring its window forward.
  startApps = shell.writeShellScript "start-login-apps" (
    lib.concatStrings (
      lib.mapAttrsToList (id: path: ''
        if [ -z "$(/usr/bin/lsappinfo find bundleid=${id})" ] && [ -d ${lib.escapeShellArg path} ]; then
          /usr/bin/open -gj ${lib.escapeShellArg path}
        fi
      '') apps
    )
  );
in
{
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
}
