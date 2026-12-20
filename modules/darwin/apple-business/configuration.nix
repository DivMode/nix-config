{
  lib,
  pkgs,
  provider,
  scope,
  studio,
  manageOrganizationDefaults,
  bootstrapSha256,
  profiles,
}:
let
  # v1.16.0 docs/data-sources/device_management_services.md and
  # internal/resources/device_management_services/data_source.go expose
  # internal/client/mdm_servers.go's serverType as servers[*].server_type.
  builtinType = "APPLE_MDM";
  bootstrap = import ../../../bootstrap/metadata.nix;
  # A successful POST can be followed by a failed GET before axm saves
  # the ID (internal/resources/{configuration,blueprint}/crud.go). Match
  # exact names and let OpenTofu skip imports already tracked in state.
  matches = kind: "\${[for obj in data.axm_${kind}.all.${kind} : obj.id if obj.name == local.name]}";
  adopt = kind: to: {
    inherit to;
    for_each = "\${length(local.${kind}) == 1 ? toset(local.${kind}) : toset([])}";
    id = "\${each.value}";
  };
  unique = kind: {
    condition = "\${length(local.${kind}) <= 1}";
    error_message = "Multiple Apple Business ${kind} named \${local.name} have IDs \${join(\", \", local.${kind})}. Resolve duplicates before applying.";
  };
  # Each plan must find the other blueprint's current recipients even when
  # its new serial has not been applied yet.
  studioName = "nix-config mac-studio";
  travelName = "nix-config travel-mac";
  common = {
    terraform = {
      required_providers.axm = {
        source = provider.provider-source-address;
        version = provider.version;
      };
      # init supplies the absolute path on the Studio.
      backend.local = { };
    };
    provider.axm = { inherit scope; };
    variable.profile.type = "string";
    variable.serial.type = "string";
    variable.peer_serial.type = "string";
    locals = {
      name = if studio then studioName else travelName;
      peer_name = if studio then travelName else studioName;
      configurations = matches "configurations";
      blueprints = matches "blueprints";
      peer_devices = "\${flatten([for bp in data.axm_blueprint.peer : tolist(bp.device_ids)])}";
      peer_users = "\${flatten([for bp in data.axm_blueprint.peer : tolist(bp.user_ids)])}";
      # Organization devices are keyed by serial. Compare the returned ID as
      # well, including when the other state still has an older assignment.
      own_devices = "\${concat(compact([var.serial]), data.axm_organization_device.mac[*].id)}";
      mini_serial = if studio then "\${var.peer_serial}" else "\${var.serial}";
      studio_users = if studio then "\${local.users}" else "\${local.peer_users}";
    };
    data.axm_configurations.all = { };
    data.axm_blueprints.all = { };
    # The list endpoint omits recipients. A detail lookup costs seven GETs
    # (blueprint/data_source.go), so skip it when assigning nobody.
    data.axm_blueprint.peer = {
      for_each = "\${toset([for b in data.axm_blueprints.all.blueprints : b.id if b.name == local.peer_name && (var.serial != \"\" || length(local.users) > 0)])}";
      id = "\${each.key}";
    };
    data.axm_apple_device_management_devices.mini = {
      count = "\${local.mini_serial != \"\" && length(local.studio_users) > 0 ? 1 : 0}";
      serial_number = "\${local.mini_serial}";
      fields = [
        "serialNumber"
        "enrolledUserId"
      ];
    };
    import = [
      (adopt "configurations" "axm_configuration.privacy")
      (adopt "blueprints" "axm_blueprint.mac")
    ]
    ++ lib.optional (!studio) {
      for_each = "\${{for key, ids in local.existing : key => ids[0] if length(ids) == 1}}";
      to = "axm_configuration.travel[each.key]";
      id = "\${each.value}";
    };
    # docs/data-sources/organization_device.md uses the serial as the GET
    # key. Check the returned identity before assigning this blueprint.
    data.axm_organization_device.mac = {
      count = "\${local.use_device && var.serial != \"\" ? 1 : 0}";
      id = "\${var.serial}";
      lifecycle.postcondition = [
        {
          condition = "\${self.serial_number == var.serial && self.released_from_org_date_time == null}";
          error_message = "The Mac must belong to Apple Business and match the configured serial number.";
        }
      ]
      ++ lib.optional (!studio) {
        condition = "\${self.status == \"ASSIGNED\"}";
        error_message = "The travel Mac's assignment status is \${self.status}. Assign it to built-in Apple Business management.";
      };
    };
    resource = {
      # docs/resources/configuration.md and internal/resources/configuration/crud.go
      # take raw XML in customSettingsValues.
      axm_configuration.privacy = {
        name = "\${local.name}";
        lifecycle.precondition = unique "configurations";
        configuration_profile = "\${file(var.profile)}";
        filename = "nix-config.mobileconfig";
        configured_for_platforms = [ "PLATFORM_MACOS" ];
      };
      axm_blueprint.mac = {
        name = "\${local.name}";
        user_group_ids = [ ];
        lifecycle.precondition = [
          (unique "blueprints")
          {
            condition = "\${var.serial == \"\" || upper(var.serial) != upper(var.peer_serial)}";
            error_message = "The Studio and travel Mac cannot share a serial number.";
          }
          {
            condition = "\${length(setintersection(local.own_devices, local.peer_devices)) == 0 && length(setintersection(local.users, local.peer_users)) == 0}";
            error_message = "A recipient of \${local.name} already belongs to \${local.peer_name}. Remove the overlap before applying.";
          }
          {
            condition = "\${alltrue([for d in flatten(data.axm_apple_device_management_devices.mini[*].devices) : !contains(local.studio_users, d.enrolled_user_id)])}";
            error_message = "The travel Mac is enrolled with the Studio blueprint's Managed Apple Account.";
          }
        ]
        ++ (
          if studio then
            [
              {
                condition = "\${!local.use_account || length(local.users) == 1}";
                error_message = "Expected exactly one matching Managed Apple Account for the Studio.";
              }
            ]
          else
            [
              {
                condition = "\${length(local.invalid_packages) == 0}";
                error_message = "Missing or duplicate Apple Business packages: \${join(\", \", local.invalid_packages)}.";
              }
              {
                condition = "\${length(local.mismatched_packages) == 0}";
                error_message = "Registered package URL, SHA-256 or bundle IDs do not match: \${join(\", \", local.mismatched_packages)}.";
              }
              {
                condition = "\${length(local.xcode) == 1}";
                error_message = "Expected one licensed Xcode app in Apple Business Apps and Books.";
              }
            ]
        );
      };
    };
  };
  studioPlan = {
    variable.target.type = "string";
    variable.account.type = "string";
    locals = {
      use_device = "\${var.target == \"device\"}";
      use_account = "\${var.target == \"user\" && var.account != \"\"}";
      users = "\${[for u in flatten(data.axm_users.studio[*].users) : u.id if u.managed_apple_account == var.account]}";
    };
    data.axm_users.studio.count = "\${local.use_account ? 1 : 0}";
    # These Optional + Computed sets must be cleared explicitly on import.
    resource.axm_blueprint.mac = {
      configuration_ids = [ "\${axm_configuration.privacy.id}" ];
      device_ids = "\${data.axm_organization_device.mac[*].id}";
      user_ids = "\${local.users}";
      app_ids = [ ];
      package_ids = [ ];
    };
  };
  travelPlan = {
    variable.bootstrap.type = "string";
    variable.warp.type = "string";
    locals = {
      use_device = true;
      users = [ ];
      expected = {
        ${bootstrap.name} = {
          inherit (bootstrap) url identifier;
          hash = if bootstrapSha256 == null then "" else lib.toLower bootstrapSha256;
        };
        ${bootstrap.warp.name} = { inherit (bootstrap.warp) url identifier hash; };
      };
      profiles = {
        bootstrap = "\${var.bootstrap}";
        warp = "\${var.warp}";
        notifications = profiles.notifications;
        services = profiles.services;
      };
      active = "\${{for key, path in local.profiles : key => path if path != \"\"}}";
      existing = "\${{for key in keys(local.active) : key => [for obj in data.axm_configurations.all.configurations : obj.id if obj.name == format(\"%s %s\", local.name, key)]}}";
      builtin = "\${[for s in data.axm_device_management_services.all.servers : s.id if s.server_type == \"${builtinType}\"]}";
      packages = "\${{for name in keys(local.expected) : name => [for p in data.axm_packages.all.packages : p if p.name == name]}}";
      invalid_packages = "\${[for name, matches in local.packages : name if length(matches) != 1]}";
      mismatched_packages = "\${[for name, want in local.expected : name if !alltrue([for p in local.packages[name] : try(p.url == want.url && lower(p.hash) == want.hash && toset(p.bundle_ids) == toset([want.identifier]), false)])]}";
      xcode = "\${[for app in data.axm_apps.all.apps : app.id if app.name == \"Xcode\" && !app.is_custom_app]}";
    };
    data.axm_apps.all = { };
    data.axm_packages.all = { };
    # docs/data-sources/organization_device_assigned_server_information.md
    # reports the ADE assignment, which exists before enrollment.
    data.axm_device_management_services.all = { };
    data.axm_organization_device_assigned_server_information.mac = {
      count = "\${length(data.axm_organization_device.mac)}";
      device_id = "\${data.axm_organization_device.mac[count.index].id}";
      lifecycle.precondition = {
        condition = "\${length(local.builtin) == 1}";
        error_message = "Expected exactly one built-in Apple Business service of type ${builtinType}.";
      };
      lifecycle.postcondition = {
        condition = "\${self.server_type == \"${builtinType}\" && self.server_id == local.builtin[0]}";
        error_message = "The travel Mac is assigned to \${self.server_name} (\${self.server_type}, ID \${self.server_id}). Expected built-in Apple Business management (ID \${local.builtin[0]}).";
      };
    };
    resource = {
      axm_configuration.travel = {
        for_each = "\${local.active}";
        name = "\${local.name} \${each.key}";
        lifecycle.precondition = {
          condition = "\${length(local.existing[each.key]) <= 1}";
          error_message = "Multiple configurations named \${local.name} \${each.key}.";
        };
        configuration_profile = "\${sensitive(file(each.value))}";
        filename = "\${each.key}.mobileconfig";
        configured_for_platforms = [ "PLATFORM_MACOS" ];
      };
      # docs/resources/blueprint.md, internal/resources/blueprint/crud.go.
      axm_blueprint.mac = {
        lifecycle.postcondition = {
          condition = "\${self.app_license_deficient == false}";
          error_message = "Apple Business reports insufficient Xcode licenses for this blueprint.";
        };
        app_ids = "\${local.xcode}";
        configuration_ids = "\${concat([axm_configuration.privacy.id], values(axm_configuration.travel)[*].id)}";
        package_ids = "\${flatten([for matches in values(local.packages) : matches[*].id])}";
        device_ids = "\${data.axm_organization_device_assigned_server_information.mac[*].device_id}";
        user_ids = [ ];
      };
    };
  };
  defaults = lib.optionalAttrs manageOrganizationDefaults {
    data.axm_device_management_service.builtin = {
      id = "\${one(local.builtin)}";
      lifecycle.precondition = {
        condition = "\${length(local.builtin) == 1}";
        error_message = "Expected exactly one built-in Apple Business service of type ${builtinType}.";
      };
    };
    # docs/resources/default_device_assignment.md describes adoption. In
    # internal/resources/default_device_assignment/crud.go even Create sends
    # the full list of families in a PATCH. Never drop another family's default.
    resource.axm_default_device_assignment.org = {
      mac = "\${data.axm_device_management_service.builtin.id}";
      lifecycle.precondition = {
        condition = "\${length(setsubtract(data.axm_device_management_service.builtin.default_product_families, [\"MAC\"])) == 0}";
        error_message = "A Mac-only assignment could replace other device families on the built-in service.";
      };
    };
  };
  plan = if studio then studioPlan else lib.recursiveUpdate travelPlan defaults;
in
pkgs.writeText "main.tf.json" (builtins.toJSON (lib.recursiveUpdate common plan))
