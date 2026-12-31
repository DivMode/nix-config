{
  config,
  lib,
  local,
  ...
}:
let
  agents = config.home-manager.users.${local.user}.launchd.agents;

  # The Herdr Server.app launcher's stderr log (../home/herdr/server-app.nix),
  # read from the agent itself so the path is declared in one place. Herdr's
  # own server log (~/.config/herdr/herdr-server.log) needs nothing here:
  # Herdr rotates it itself at 5 MB (src/logging.rs, DEFAULT_MAX_LOG_BYTES).
  herdrLauncherLog = agents.herdr-server.config.StandardErrorPath;

  # BareDeck's own login item (DivMode/baredeck src/service/launchd.rs,
  # `definition`) writes its output here. It logs only errors, but a deck
  # that keeps failing to start logs a line at every launchd restart, so the
  # log can grow without bound. Each restart reopens the log, so a rotation
  # takes effect at the next one.
  baredeckLog = "${
    config.home-manager.users.${local.user}.home.homeDirectory
  }/Library/Logs/baredeck.log";

  # The CI runner VMs' supervisors (../home/ci-runner-vm.nix). Each writes a
  # line for every job its slots take, about 130 KB a day for a 12-slot VM
  # (measured 2026-12-03), and opens its log for each line, so a rotation
  # takes effect at once. The VM launchers' logs are left out: a launcher
  # keeps its log open, so after a rotation its lines would land in the
  # archive, and it writes only while provisioning, 76 KB in six days.
  ciRunnerLogs = lib.unique (
    lib.mapAttrsToList (_: agent: agent.config.StandardOutPath) (
      lib.filterAttrs (name: agent: lib.hasPrefix "ci-runner-supervisor-" name && agent.enable) agents
    )
  );

  # The release services (./release-socket.nix). Each release appends its
  # whole output, and the service opens the log for every connection, so a
  # rotation takes effect at the next release.
  releaseSocketLogs = lib.mapAttrsToList (_: agent: agent.config.StandardErrorPath) (
    lib.filterAttrs (name: agent: lib.hasPrefix "release-socket-" name && agent.enable) agents
  );

  # The job that mounts the CI runners' disks (./github-runners.nix). While a
  # mount keeps failing it logs every minute, and each try opens the log anew.
  runnerStorageLogs = lib.optional (
    agents ? github-runner-storage
  ) agents.github-runner-storage.config.StandardErrorPath;

  # The travel Mac's tunnel home (./home-vpn.nix). Its key job logs a line for each
  # failed try, one a minute while 1Password cannot be reached.
  homeVpnKeyLogs = lib.optional (agents ? home-vpn-key) agents.home-vpn-key.config.StandardErrorPath;
  homeVpnLogs = lib.optional (
    config.launchd.daemons ? home-vpn
  ) config.launchd.daemons.home-vpn.serviceConfig.StandardErrorPath;
in
{
  # Rotated by macOS's own newsyslog, which launchd already runs hourly for
  # the system logs and which reads every file in /etc/newsyslog.d; checking
  # one more file's size costs nothing measurable.
  #
  # Fields: file, owner:group, mode, archives kept, size in KB, when, flags.
  # Rotate past 1 MB, keep 3, so a log can never take more than about 4 MB.
  # For the Herdr launcher that is years away: it logs a line only when it
  # starts or restarts the server, 790 bytes on its first day. `*`: by size
  # only. `N`: there is no process to signal. No compression: launchd keeps
  # the file open, so after a rotation the agent writes into the renamed copy
  # until it restarts, and compressing would delete that copy and lose those
  # lines.
  environment.etc."newsyslog.d/nix-config.conf".text =
    lib.concatMapStrings (log: "${log}  ${local.user}:staff  644  3  1024  *  N\n") (
      [
        herdrLauncherLog
        baredeckLog
      ]
      ++ ciRunnerLogs
      ++ releaseSocketLogs
      ++ runnerStorageLogs
      ++ homeVpnKeyLogs
    )
    + lib.concatMapStrings (log: "${log}  root:wheel  644  3  1024  *  N\n") homeVpnLogs;
}
