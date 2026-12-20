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
  bootstrapItem = local.onePassword.travelBootstrapReference or null;
  warpItem = local.onePassword.travelWarpReference or null;
  launcherItem = local.onePassword.travelLauncherReference or null;
  references = {
    appleBusinessApiReference = item;
    travelLauncherReference = launcherItem;
    travelWarpReference = warpItem;
  }
  // lib.optionalAttrs (!cfg.dropBootstrap) { travelBootstrapReference = bootstrapItem; };
  missing =
    lib.optional (cfg.warpTeamIdentifier == null) "appleBusiness.warpTeamIdentifier"
    ++ map (name: "onePassword.${name}") (
      builtins.attrNames (lib.filterAttrs (_: value: value == null) references)
    );
  command = import ./package.nix {
    inherit
      lib
      pkgs
      item
      log
      missing
      bootstrapItem
      warpItem
      launcherItem
      ;
    inherit (cfg)
      manageOrganizationDefaults
      travelSerial
      extraConfigurations
      extraPackages
      dropBootstrap
      warpTeamIdentifier
      ;
    inherit (config.system.build) travelPrivacy;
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
    enable = lib.mkEnableOption "delivery of the travel Mac blueprint through Apple Business";
    manageOrganizationDefaults = lib.mkEnableOption "ownership of the organization's Mac assignment on this host alone";
    travelSerial = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[A-Za-z0-9]+");
      default = null;
      description = "Serial of the mini to assign, or null for an empty blueprint.";
    };
    warpTeamIdentifier = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[A-Z0-9]{10}");
      default = null;
      description = "Developer team responsible for the travel network client's background services.";
    };
    extraConfigurations = lib.mkOption {
      type = lib.types.listOf lib.types.nonEmptyStr;
      default = [ ];
      description = "Exact names of additional registered custom configurations.";
    };
    extraPackages = lib.mkOption {
      type = lib.types.listOf lib.types.nonEmptyStr;
      default = [ ];
      description = "Exact names of additional registered packages.";
    };
    dropBootstrap = lib.mkEnableOption "removing the enrollment profile after setup";
  };

  config = lib.mkIf (cfg.enable && item != null) {
    assertions = lib.mapAttrsToList (name: reference: {
      assertion =
        reference == null
        || (builtins.isString reference && builtins.match "op://[^/]+/[^/]+" reference != null);
      message = "onePassword.${name} must be a Connect item reference.";
    }) references;
    system.activationScripts.postActivation.text = gate.record;
    system.build.apple-business = command;
    environment.systemPackages = [
      command
      gate.check
    ];
    environment.etc."newsyslog.d/nix-config.conf".text = "${log}  root:wheel  600  3  1024  *  N\n";
  };
}
