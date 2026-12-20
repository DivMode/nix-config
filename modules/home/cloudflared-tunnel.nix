{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  tokenReference = local.cloudflareTunnel.tokenReference or null;
  log = "${config.home.homeDirectory}/Library/Logs/cloudflared-tunnel.log";

  start =
    assert lib.assertMsg (
      builtins.isString tokenReference
      && builtins.match "op://[^/\r\n]+/[^/\r\n]+/[^/?\r\n]+" tokenReference != null
    ) "cloudflareTunnel.tokenReference must be an op://vault/item/field reference.";
    shell.writeShellApplication {
      name = "cloudflared-tunnel";
      runtimeInputs = [ pkgs.coreutils ];
      text = ''
        umask 077
        state=${lib.escapeShellArg "${config.xdg.stateHome}/cloudflared-tunnel"}
        install -d -m 0700 "$state"
        next=$(mktemp "$state/token.XXXXXX")
        trap 'if [[ -e "$next" ]]; then unlink "$next"; fi' EXIT

        # The reader writes only the field to stdout and exits nonzero on error.
        ${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-read.py \
          ${lib.escapeShellArg config.nixConfig.secrets.onePassword.connect.envPath} \
          ${lib.escapeShellArg tokenReference} > "$next"
        mv -T "$next" "$state/token"
        # Warnings and errors only: newsyslog renames the log without
        # signalling, so a long-running connector keeps writing into the
        # renamed copy until it restarts (../darwin/log-rotation.nix). At the
        # default info level every reconnect would grow that copy.
        exec ${lib.getExe pkgs.cloudflared} tunnel --no-autoupdate --loglevel warn \
          run --token-file "$state/token"
      '';
    };
in
{
  # A login agent, like the other always-on services here: FileVault is on, so
  # after a restart nothing runs until the owner's password, which also logs
  # the owner in (see ./ci-runner-vm.nix); a LaunchDaemon would start no
  # sooner. It stops only on logout.
  launchd.agents.cloudflared-tunnel = lib.mkIf (tokenReference != null) {
    enable = true;
    config = {
      ProgramArguments = [ (lib.getExe start) ];
      RunAtLoad = true;
      KeepAlive = true;
      ThrottleInterval = 30;
      # Not Background: Darwin's background policy lowers network priority,
      # and every remote connection to the home servers passes through here.
      ProcessType = "Standard";
      StandardOutPath = log;
      StandardErrorPath = log;
    };
  };
}
