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
        exec ${lib.getExe pkgs.cloudflared} tunnel --no-autoupdate run --token-file "$state/token"
      '';
    };
in
{
  launchd.agents.cloudflared-tunnel = lib.mkIf (tokenReference != null) {
    enable = true;
    config = {
      ProgramArguments = [ (lib.getExe start) ];
      RunAtLoad = true;
      KeepAlive = true;
      ThrottleInterval = 30;
      ProcessType = "Background";
      StandardOutPath = log;
      StandardErrorPath = log;
    };
  };
}
