{
  lib,
  pkgs,
  provider,
  scope,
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
  mac = {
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
    variable.bootstrap.type = "string";
    variable.warp.type = "string";
    variable.serial.type = "string";
    locals = {
      expected = {
        ${bootstrap.name} = {
          inherit (bootstrap) url identifier;
          hash = if bootstrapSha256 == null then "" else lib.toLower bootstrapSha256;
        };
        ${bootstrap.warp.name} = { inherit (bootstrap.warp) url identifier hash; };
      };
      name = "nix-config \${var.serial == \"\" ? \"travel-mac\" : var.serial}";
      profiles = {
        bootstrap = "\${var.bootstrap}";
        warp = "\${var.warp}";
        notifications = profiles.notifications;
        services = profiles.services;
      };
      active = "\${{for key, path in local.profiles : key => path if path != \"\"}}";
      existing = "\${{for key in keys(local.active) : key => [for obj in data.axm_configurations.all.configurations : obj.id if obj.name == format(\"%s %s\", local.name, key)]}}";
      configurations = matches "configurations";
      blueprints = matches "blueprints";
      builtin = "\${[for s in data.axm_device_management_services.all.servers : s.id if s.server_type == \"${builtinType}\"]}";
      packages = "\${{for name in keys(local.expected) : name => [for p in data.axm_packages.all.packages : p if p.name == name]}}";
      invalid_packages = "\${[for name, matches in local.packages : name if length(matches) != 1]}";
      mismatched_packages = "\${[for name, want in local.expected : name if !alltrue([for p in local.packages[name] : try(p.url == want.url && lower(p.hash) == want.hash && toset(p.bundle_ids) == toset([want.identifier]), false)])]}";
      xcode = "\${[for app in data.axm_apps.all.apps : app.id if app.name == \"Xcode\" && !app.is_custom_app]}";
    };
    data.axm_apps.all = { };
    data.axm_packages.all = { };
    data.axm_configurations.all = { };
    data.axm_blueprints.all = { };
    import = [
      (adopt "configurations" "axm_configuration.privacy")
      {
        for_each = "\${{for key, ids in local.existing : key => ids[0] if length(ids) == 1}}";
        to = "axm_configuration.travel[each.key]";
        id = "\${each.value}";
      }
      (adopt "blueprints" "axm_blueprint.mac")
    ];
    # docs/data-sources/organization_device.md uses the serial as the GET
    # key. Check the returned identity before assigning this blueprint.
    data.axm_organization_device.mac = {
      count = "\${var.serial == \"\" ? 0 : 1}";
      id = "\${var.serial}";
      lifecycle.postcondition = [
        {
          condition = "\${self.serial_number == var.serial && self.released_from_org_date_time == null}";
          error_message = "The travel Mac must belong to Apple Business and match the configured serial number.";
        }
        {
          condition = "\${self.status == \"ASSIGNED\"}";
          error_message = "The travel Mac's assignment status is \${self.status}. Assign it to built-in Apple Business management.";
        }
      ];
    };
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
      # docs/resources/configuration.md and internal/resources/configuration/crud.go
      # take raw XML in customSettingsValues.
      axm_configuration.privacy = {
        name = "\${local.name}";
        lifecycle.precondition = unique "configurations";
        configuration_profile = "\${file(var.profile)}";
        filename = "nix-config.mobileconfig";
        configured_for_platforms = [ "PLATFORM_MACOS" ];
      };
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
        name = "\${local.name}";
        lifecycle.precondition = [
          (unique "blueprints")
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
        ];
        lifecycle.postcondition = {
          condition = "\${self.app_license_deficient == false}";
          error_message = "Apple Business reports insufficient Xcode licenses for this blueprint.";
        };
        app_ids = "\${local.xcode}";
        configuration_ids = "\${concat([axm_configuration.privacy.id], values(axm_configuration.travel)[*].id)}";
        package_ids = "\${flatten([for matches in values(local.packages) : matches[*].id])}";
        device_ids = "\${data.axm_organization_device_assigned_server_information.mac[*].device_id}";
        # Both are Optional + Computed (blueprint/resource.go). Clear any
        # recipients inherited from an imported blueprint.
        user_ids = [ ];
        user_group_ids = [ ];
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
in
pkgs.writeText "main.tf.json" (builtins.toJSON (lib.recursiveUpdate mac defaults))
