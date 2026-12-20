{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  cfg = config.appleBusiness;
  item = local.onePassword.appleBusinessApiReference or null;
  command = import ./package.nix {
    inherit
      lib
      pkgs
      item
      log
      ;
    inherit (cfg) manageOrganizationDefaults;
    connectEnv = config.home-manager.users.${local.user}.nixConfig.secrets.onePassword.connect.envPath;
  };
  log = "/var/log/nix-apple-business.log";
  gate = import ../sync-gate.nix {
    inherit pkgs log;
    name = "apple-business";
    stamp = "/var/run/nix-apple-business-sync-succeeded";
    command = "${lib.getExe command} sync";
  };
in
{
  options.appleBusiness = {
    enable = lib.mkEnableOption "delivery of this Mac's privacy profile through Apple Business";
    manageOrganizationDefaults = lib.mkEnableOption "ownership of the organization's Mac assignment on this host alone";
  };

  config = lib.mkIf (cfg.enable && item != null) {
    # agent-launcher.nix writes the finished profile in the earlier launchd phase.
    system.activationScripts.postActivation.text = gate.record;
    system.build.apple-business = command;
    environment.systemPackages = [
      command
      gate.check
    ];
    environment.etc."newsyslog.d/nix-config.conf".text = "${log}  root:wheel  600  3  1024  *  N\n";
  };
}
