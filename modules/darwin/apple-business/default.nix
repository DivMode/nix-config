{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  cfg = config.appleBusiness;
  travel = cfg.bootstrapSha256 != null;
  item = local.onePassword.appleBusinessApiReference or null;
  bootstrapItem = local.onePassword.travelBootstrapReference or null;
  warpItem = local.onePassword.travelWarpReference or null;
  launcherItem = local.onePassword.travelLauncherReference or null;
  enrollment = lib.optionalAttrs (travel && !cfg.dropBootstrap) {
    connectHost = local.onePassword.connectHost;
    connectFallbackHost = local.onePassword.connectFallbackHost or null;
    connectFallbackClientIdReference = local.onePassword.connectFallbackClientIdReference or null;
    connectFallbackClientSecretReference =
      local.onePassword.connectFallbackClientSecretReference or null;
  };
  references = {
    appleBusinessApiReference = item;
  }
  // lib.optionalAttrs travel {
    travelLauncherReference = launcherItem;
    travelWarpReference = warpItem;
  }
  // lib.optionalAttrs (travel && !cfg.dropBootstrap) { travelBootstrapReference = bootstrapItem; };
  missing = map (name: "onePassword.${name}") (
    builtins.attrNames (lib.filterAttrs (_: value: value == null) (references // enrollment))
  );
  # Preserve the travel command, addresses and backend across the split.
  channel =
    studio:
    let
      name = if studio then "apple-business-studio" else "apple-business";
      log = "/var/log/nix-${name}.log";
      command = import ./package.nix {
        inherit
          lib
          pkgs
          item
          log
          name
          studio
          cfg
          missing
          bootstrapItem
          enrollment
          warpItem
          launcherItem
          ;
        inherit (config.system.build) agentPrivacy;
        connectEnv = config.home-manager.users.${local.user}.nixConfig.secrets.onePassword.connect.envPath;
      };
      gate = import ../sync-gate.nix {
        inherit pkgs log name;
        stamp = "/var/run/nix-${name}-sync-succeeded";
        command = "${lib.getExe command} sync";
      };
    in
    {
      system.activationScripts.postActivation.text = gate.record;
      system.build.${name} = command;
      environment.systemPackages = [
        command
        gate.check
      ];
      environment.etc."newsyslog.d/nix-config.conf".text = "${log}  root:wheel  600  3  1024  *  N\n";
    };
in
{
  options.appleBusiness = {
    enable = lib.mkEnableOption "delivery of the Studio and travel blueprints through Apple Business";
    manageOrganizationDefaults = lib.mkEnableOption "verification, on this host alone, that new Macs default to built-in Apple Business management";
    studioSerial = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[A-Za-z0-9]+");
      default = null;
      description = "Serial of the Studio's organization device.";
    };
    travelSerial = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[A-Za-z0-9]+");
      default = null;
      description = "Serial of the mini to assign, or null to create no travel blueprint yet.";
    };
    bootstrapUrl = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "https://[^[:space:]]+");
      default = null;
      description = "Anonymous HTTPS URL of the signed bootstrap release asset.";
    };
    bootstrapRepository = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "https://[A-Za-z0-9.-]+/[A-Za-z0-9./_-]+");
      default = null;
      description = "HTTPS clone URL the mini's bootstrap reads from its managed enrollment settings, so the signed package names no repository.";
    };
    bootstrapSha256 = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[a-fA-F0-9]{64}");
      default = null;
      description = "SHA-256 of the signed bootstrap release asset.";
    };
    dropBootstrap = lib.mkEnableOption "removing the enrollment profile after setup";
  };

  config = lib.mkIf (cfg.enable && item != null) (
    lib.mkMerge [
      (channel true)
      (lib.mkIf travel (channel false))
      {
        assertions = [
          {
            assertion = (cfg.bootstrapUrl == null) == (cfg.bootstrapSha256 == null);
            message = "appleBusiness.bootstrapUrl and appleBusiness.bootstrapSha256 must be set together.";
          }
          {
            assertion = !(travel && !cfg.dropBootstrap) || cfg.bootstrapRepository != null;
            message = "appleBusiness.bootstrapRepository must be set while the travel enrollment profile is delivered.";
          }
        ]
        ++ lib.mapAttrsToList (name: reference: {
          assertion =
            reference == null
            || (builtins.isString reference && builtins.match "op://[^/]+/[^/]+" reference != null);
          message = "onePassword.${name} must be a Connect item reference.";
        }) references;
      }
    ]
  );
}
