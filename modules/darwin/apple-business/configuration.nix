{
  lib,
  pkgs,
  provider,
  scope,
  studio,
  assigned,
  manageOrganizationDefaults,
  bootstrapUrl,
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
      # Organization devices are keyed by serial. Compare the returned ID as
      # well, including when the other state still has an older assignment.
      own_devices = "\${concat(compact([var.serial]), data.axm_organization_device.mac[*].id)}";
    };
    data.axm_configurations.all = { };
    data.axm_blueprints.all = { };
    # The list endpoint omits recipients. A detail lookup costs seven GETs
    # (blueprint/data_source.go), so skip it when assigning nobody.
    data.axm_blueprint.peer = {
      for_each = "\${toset([for b in data.axm_blueprints.all.blueprints : b.id if b.name == local.peer_name && var.serial != \"\"])}";
      id = "\${each.key}";
    };
    import = [
      (adopt "configurations" "axm_configuration.privacy")
      {
        to = "axm_blueprint.mac[0]";
        for_each = "\${length(local.blueprints) == 1 && var.serial != \"\" ? toset(local.blueprints) : toset([])}";
        id = "\${each.value}";
      }
    ]
    ++ lib.optional (!studio) {
      for_each = "\${{for key, ids in local.existing : key => ids[0] if length(ids) == 1}}";
      to = "axm_configuration.travel[each.key]";
      id = "\${each.value}";
    };
    # docs/data-sources/organization_device.md uses the serial as the GET
    # key. Check the returned identity before assigning this blueprint.
    data.axm_organization_device.mac = {
      count = "\${var.serial != \"\" ? 1 : 0}";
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
        # Travel prerequisites are checked before the mini has a serial too.
        lifecycle.precondition = [
          (unique "configurations")
        ]
        ++ lib.optionals (!studio) [
          {
            condition = "\${length(local.invalid_packages) == 0}";
            error_message = "Missing or duplicate Apple Business packages: \${join(\", \", local.invalid_packages)}.";
          }
          {
            condition = "\${length(local.mismatched_packages) == 0}";
            error_message = "Registered package URL, SHA-256 or bundle IDs do not match: \${join(\", \", local.mismatched_packages)}.";
          }
          {
            condition = "\${length(local.xcode) <= 1}";
            error_message = "Multiple licensed Xcode apps in Apple Business Apps and Books.";
          }
        ];
        configuration_profile = "\${file(var.profile)}";
        filename = "nix-config.mobileconfig";
        configured_for_platforms = [ "PLATFORM_MACOS" ];
      };
      axm_blueprint.mac = {
        # POST /v1/blueprints answers 409 ENTITY_ERROR.RELATIONSHIP.INVALID.MISSING_MEMBERS
        # without orgDevices, users or userGroups (Studio sync log, 2026-12-20).
        # Only a serial supplies a member, so create the blueprint with it.
        count = "\${var.serial != \"\" ? 1 : 0}";
        name = "\${local.name}";
        # Explicit empty sets clear user and group assignments on import.
        user_ids = [ ];
        user_group_ids = [ ];
        lifecycle.precondition = [
          (unique "blueprints")
          {
            condition = "\${var.serial == \"\" || upper(var.serial) != upper(var.peer_serial)}";
            error_message = "The Studio and travel Mac cannot share a serial number.";
          }
          {
            condition = "\${length(setintersection(local.own_devices, local.peer_devices)) == 0}";
            error_message = "A device of \${local.name} already belongs to \${local.peer_name}. Remove the overlap before applying.";
          }
        ];
        # A serial dropped from local.nix, for example by restoring an older
        # backup, would otherwise delete the live blueprint during sync.
        lifecycle.prevent_destroy = !assigned;
      };
    };
  };
  studioPlan = {
    # These Optional + Computed sets must be cleared explicitly on import.
    resource.axm_blueprint.mac = {
      configuration_ids = [ "\${axm_configuration.privacy.id}" ];
      device_ids = "\${data.axm_organization_device.mac[*].id}";
      app_ids = [ ];
      package_ids = [ ];
    };
  };
  travelPlan = {
    variable.bootstrap.type = "string";
    variable.warp.type = "string";
    locals = {
      expected = {
        ${bootstrap.name} = {
          inherit (bootstrap) identifier;
          url = if bootstrapUrl == null then "" else bootstrapUrl;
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
    # Apps and Books licenses even free apps only after the organization's tax
    # status is approved (support.apple.com/guide/business/axmb43b66449). A
    # failed check warns without stopping the plan, so the mini enrolls with
    # the Command Line Tools and the first sync after licensing adds Xcode.
    check.xcode_license."assert" = [
      {
        condition = "\${length(local.xcode) == 1}";
        error_message = "No licensed Xcode in Apple Business Apps and Books. The travel blueprint applies without it.";
      }
    ];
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
          condition = "\${self.app_license_deficient != true}";
          error_message = "Apple Business reports insufficient Xcode licenses for this blueprint.";
        };
        app_ids = "\${local.xcode}";
        configuration_ids = "\${concat([axm_configuration.privacy.id], values(axm_configuration.travel)[*].id)}";
        package_ids = "\${flatten([for matches in values(local.packages) : matches[*].id])}";
        device_ids = "\${data.axm_organization_device_assigned_server_information.mac[*].device_id}";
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
      # The API role cannot edit device management services (PATCH
      # /v1/mdmServers answered 403 FORBIDDEN_ERROR, travel sync log,
      # 2026-12-21). The portal owns the default; sync only verifies it.
      lifecycle.postcondition = {
        condition = "\${contains(self.default_product_families, \"MAC\")}";
        error_message = "New Macs do not default to built-in Apple Business management. Set the Mac default assignment to it in the Apple Business portal.";
      };
    };
    # Earlier releases managed the assignment. Forget it without a PATCH.
    removed = [
      {
        from = "axm_default_device_assignment.org";
        lifecycle.destroy = false;
      }
    ];
  };
  plan = if studio then studioPlan else lib.recursiveUpdate travelPlan defaults;
in
# One value per line: OpenTofu quotes the source line in every diagnostic,
# and a single-line file put the whole configuration, the private package
# URL included, into plan output (provider migration notice, 2026-12-20).
(pkgs.formats.json { }).generate "main.tf.json" (lib.recursiveUpdate common plan)
