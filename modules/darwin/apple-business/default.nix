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
  enrollment = lib.optionalAttrs travel {
    studioTokenReference = local.onePassword.connectReference;
    studioTokenItem = (import ../../../lib/host-identity.nix).connectItemId local.onePassword.connectReference;
    connectHost = local.onePassword.connectHost;
    connectFallbackHost = local.onePassword.connectFallbackHost or null;
    connectFallbackClientIdReference = local.onePassword.connectFallbackClientIdReference or null;
    connectFallbackClientSecretReference =
      local.onePassword.connectFallbackClientSecretReference or null;
  };
  references = {
    appleBusinessApiReference = item;
  }
  // lib.optionalAttrs travel { travelLauncherReference = launcherItem; }
  // lib.optionalAttrs travel {
    travelBootstrapReference = bootstrapItem;
    travelWarpReference = warpItem;
  };
  missing = map (name: "onePassword.${name}") (
    builtins.attrNames (lib.filterAttrs (_: value: value == null) (references // enrollment))
  );
  # Separate manual commands retain both backends. Rebuilds never select a recipient.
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
    in
    {
      system.build.${name} = command;
      environment.systemPackages = [ command ];
      environment.etc."newsyslog.d/nix-config.conf".text = "${log}  root:wheel  600  3  1024  *  N\n";
    };
in
{
  options.appleBusiness = {
    enable = lib.mkEnableOption "delivery of the Studio and travel blueprints through Apple Business";
    manageOrganizationDefaults = lib.mkEnableOption "verification, on this host alone, that new Macs default to built-in Apple Business management";
    bootstrapUrl = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "https://[^[:space:]]+");
      default = null;
      description = "Anonymous HTTPS URL of the signed bootstrap release asset.";
    };
    bootstrapRepository = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "https://[A-Za-z0-9.-]+/[A-Za-z0-9./_-]+");
      default = null;
      description = "HTTPS clone URL the travel Mac's bootstrap reads from its managed enrollment settings, so the signed package names no repository.";
    };
    bootstrapSha256 = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[a-fA-F0-9]{64}");
      default = null;
      description = "SHA-256 of the signed bootstrap release asset.";
    };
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
            assertion = !travel || cfg.bootstrapRepository != null;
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
