# One-shot handoff of ~/.t3 from the T3 Code desktop app's own server to
# T3's background service, opted into by local.nix `t3Code.serviceHandoff`.
# The procedure and its phases are in docs/operations/t3-host.md.
#
# It runs from launchd, outside T3's process tree, because `t3 service
# install` run inside a live T3 server can stop its own caller
# (pingdotgg/t3code#28552). The service it installs is T3's own LaunchAgent
# (com.t3tools.t3code.service), written by T3's installer from the launcher
# that ships in the app, so the service always matches the app's version.
#
# The state file keeps it one-shot: once a run ends in completed, rolled_back,
# rollback_failed, expired or blocked, every later start (login, reload) only
# logs that it is inert. Changing `id` arms a fresh handoff.
{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  handoff = (local.t3Code or { }).serviceHandoff or null;
  home = config.home.homeDirectory;
  program = pkgs.rustPlatform.buildRustPackage {
    pname = "t3-service-handoff";
    version = "0.1.0";
    src = ./t3-service-handoff;
    cargoLock.lockFile = ./t3-service-handoff/Cargo.lock;
    meta.mainProgram = "t3-service-handoff";
  };
  stateDir = "${home}/Library/Application Support/t3-service-handoff/${handoff.id}";
  arguments = [
    "--t3"
    "${home}/.t3/bin/t3"
    "--home"
    "${home}/.t3"
    "--bundle-id"
    "com.t3tools.t3code"
    "--state-dir"
    stateDir
    "--max-wait-hours"
    (toString (handoff.maxWaitHours or 48))
  ];
in
lib.mkIf (handoff != null) {
  home.packages = [
    (shell.writeShellScriptBin "t3-service-handoff-check" ''
      exec ${lib.getExe program} check ${lib.escapeShellArgs arguments}
    '')
  ];

  launchd.agents.t3-service-handoff = {
    enable = true;
    config = {
      ProgramArguments = [
        (lib.getExe program)
        "run"
      ]
      ++ arguments;
      EnvironmentVariables.PATH = "/etc/profiles/per-user/${local.user}/bin:/run/current-system/sw/bin:/usr/bin:/bin:/usr/sbin:/sbin";
      RunAtLoad = true;
      ProcessType = "Interactive";
      StandardOutPath = "${home}/Library/Logs/t3-service-handoff.log";
      StandardErrorPath = "${home}/Library/Logs/t3-service-handoff.log";
    };
  };
}
