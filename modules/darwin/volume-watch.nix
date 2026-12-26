# Notices when files on the external drive stop opening, and says what to do.
# Studio only: there the checkouts and caches live on that drive.
#
# macOS asks a question before a new program may open files on an external
# drive, and until somebody answers, the other programs that open files there
# can wait as well: for 35 minutes on 2026-12-22 (./release-socket.nix) and for
# 84 on 2026-12-26, with the Mac online and its internal disk fine. Nothing
# reported it. docs/operations/volume-watch.md is for whoever has to end one.
{
  host,
  lib,
  local,
  pkgs,
  ...
}:
let
  # The drive the caches are on: "/Volumes/Name" of "/Volumes/Name/Caches".
  onDrive = builtins.match "(/Volumes/[^/]+)/.*" (toString (local.cacheDirectory or ""));
  volume = lib.head onDrive;

  package = pkgs.callPackage ./volume-watch/package.nix { };
  log = "${local.homeDirectory}/Library/Logs/volume-watch.log";

  # The status as an app, for a screen that has Finder but no working shell.
  # Without arguments the program shows a dialog.
  app = pkgs.runCommand "drive-status-app" { } ''
    contents="$out/Drive Status.app/Contents"
    mkdir -p "$contents/MacOS"
    cp ${lib.getExe package} "$contents/MacOS/volume-watch"
    cp ${
      pkgs.writeText "Info.plist" (
        lib.generators.toPlist { escape = true; } {
          CFBundleExecutable = "volume-watch";
          CFBundleIdentifier = "org.nix-config.drive-status";
          CFBundleName = "Drive Status";
          CFBundlePackageType = "APPL";
          CFBundleVersion = package.version;
          CFBundleShortVersionString = package.version;
          LSUIElement = true;
        }
      )
    } "$contents/Info.plist"
  '';
in
lib.mkIf (host == "example-mac" && onDrive != null) {
  # `volume-watch status`, at /run/current-system/sw/bin.
  environment.systemPackages = [ package ];

  # One line for each change of state, and one a minute while the drive gives
  # errors. Every check opens the log anew, so a rotation takes effect at once.
  environment.etc."newsyslog.d/volume-watch.conf".text = ''
    ${log}  ${local.user}:staff  644  3  1024  *  N
  '';

  home-manager.users.${local.user} = {
    # A link, not a package's app. nix-darwin writes into each app it puts in
    # /Applications/Nix Apps at every rebuild, and resets the App Management
    # permission when that fails (its modules/system/applications.nix), which
    # raises a question of its own.
    home.file."Applications/Drive Status.app".source = "${app}/Drive Status.app";

    # An agent, so that it waits where the owner's programs wait: at the
    # permission service of the login session. A daemon's requests go to the
    # system's, which kept answering (./release-socket.nix).
    #
    # Started anew for each check, not resident, because macOS remembers an
    # answer for a while for a process that keeps running
    # (./release-socket.nix), and such a check would see nothing wrong.
    # launchd starts no second one while a check still waits.
    #
    # It opens the drive's file only when macOS already lets
    # nix-agent-launcher (./agent-launcher.nix) use external drives, so it
    # never raises that question itself. Ending a waiting check does not
    # withdraw its question: right after the release on 2026-12-26, sandboxd
    # logged some 5,000 requests in 30 s as "Failed to create Attribution
    # Chain", most likely because the programs that made them were gone. So a
    # check waits up to ten minutes instead of a new one starting each minute.
    launchd.agents.volume-watch = {
      enable = true;
      config = {
        ProgramArguments = [
          (lib.getExe package)
          "run"
          # The drive's own mount marker: 72 bytes that say what the file is.
          "--file"
          "${volume}/.ssd-ready"
        ];
        RunAtLoad = true;
        StartInterval = 60;
        # Both internal, so that nothing but the check itself needs the drive.
        WorkingDirectory = "/";
        EnvironmentVariables.TMPDIR = "/private/tmp";
        StandardErrorPath = log;
      };
    };
  };
}
