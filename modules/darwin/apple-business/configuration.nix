{
  lib,
  pkgs,
  provider,
  scope,
  studio,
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
  studioName = "nix-config mac-studio";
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
    error_message = "Multiple Apple Business ${kind} named \${local.name}. Resolve duplicates before applying.";
  };
  common = {
    terraform = {
      required_providers.axm = {
        source = provider.provider-source-address;
        version = provider.version;
      };
      backend.local = { };
    };
    provider.axm = { inherit scope; };
    variable.profile.type = "string";
    locals = {
      name = if studio then studioName else "nix-config travel-mac";
      configurations = matches "configurations";
      blueprints = matches "blueprints";
      other_configs = "\${flatten([for b in data.axm_blueprint.members : tolist(b.configuration_ids) if b.name != local.name])}";
      current = "\${[for id in local.blueprints : data.axm_blueprint.members[id]]}";
    };
    data.axm_configurations.all = { };
    data.axm_blueprints.all = { };
    # The list endpoint omits recipients. Never move an existing assignment.
    data.axm_blueprint.members = {
      for_each = "\${toset([for b in data.axm_blueprints.all.blueprints : b.id])}";
      id = "\${each.key}";
    };
    import = [
      (adopt "configurations" "axm_configuration.privacy")
      (adopt "blueprints" "axm_blueprint.mac[0]")
    ]
    ++ lib.optional (!studio) {
      for_each = "\${{for key, ids in local.existing : key => ids[0] if length(ids) == 1}}";
      to = "axm_configuration.travel[each.key]";
      id = "\${each.value}";
    };
    resource = {
      axm_configuration.privacy = {
        name = "\${local.name}";
        lifecycle.prevent_destroy = true;
        lifecycle.ignore_changes = [ "name" ];
        lifecycle.postcondition = {
          condition = "\${self.name == local.name}";
          error_message = "The privacy configuration was renamed. Reconcile it before changing permissions.";
        };
        lifecycle.precondition = [
          (unique "configurations")
          (unique "blueprints")
          {
            condition = "\${length(setintersection(local.configurations, local.other_configs)) == 0}";
            error_message = "The privacy configuration is also attached to another settings list.";
          }
        ]
        ++ lib.optional studio {
          condition = "\${length(local.owners) == 1 && alltrue([for b in local.current : length(b.device_ids) == 0 && length(b.user_group_ids) == 0 && b.user_ids == toset(local.owners)])}";
          error_message = "Expected one active internal administrator and no other Studio recipients.";
        }
        ++ lib.optionals (!studio) [
          {
            condition = "\${alltrue([for b in local.current : length(b.user_ids) + length(b.user_group_ids) == 0])}";
            error_message = "Remove users and groups from the travel settings list in Apple Business before syncing.";
          }
          {
            condition = "\${alltrue([for b in local.current : length(setintersection(b.device_ids, local.studio_devices)) == 0])}";
            error_message = "A device belongs to both the Studio and travel settings lists. Resolve the overlap in Apple Business.";
          }
          {
            condition = "\${var.bootstrap != \"\" && var.warp != \"\"}";
            error_message = "Incomplete credential profiles.";
          }
          {
            # On 2026-12-21 UTC the unsaved Apple Business list's picker offered
            # to replace permissions when adding a second notifications payload.
            # Distinct managed preference domains and service rules can coexist.
            condition = "\${length(local.notification_payloads) <= 1}";
            error_message = "Multiple com.apple.notificationsettings payloads in the travel settings. Combine them in the permissions profile.";
          }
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
        # The owner creates the travel list with its first Mac in Apple Business.
        count = if studio then 1 else "\${local.has_list ? 1 : 0}";
        name = "\${local.name}";
        # Do not silently retarget an object renamed in Apple Business.
        # Keep its refreshed name visible in the plan and fail on drift.
        lifecycle.prevent_destroy = true;
        # axm 1.16 diffs every relationship on update (blueprint/crud.go).
        # Configure empty sets for creation and pass refreshed travel
        # recipients through unchanged, even when updating apps or settings.
        lifecycle.ignore_changes = [
          "name"
        ]
        ++ lib.optionals (!studio) [
          "device_ids"
          "user_ids"
          "user_group_ids"
        ];
        lifecycle.postcondition = [
          {
            condition = "\${self.name == local.name && self.app_license_deficient != true}";
            error_message = "The managed settings list was renamed or has insufficient app licenses.";
          }
        ]
        ++ lib.optional (!studio) {
          # The provider refreshes the resource independently of the list details.
          condition = "\${length(self.user_ids) + length(self.user_group_ids) == 0}";
          error_message = "The refreshed travel settings list contains users or groups.";
        };
        user_group_ids = [ ];
        device_ids = [ ];
      };
    };
  };
  studioPlan = {
    data.axm_users.all = { };
    locals.owners = "\${[for u in data.axm_users.all.users : u.id if u.status == \"ACTIVE\" && u.is_external_user == false && try(length(u.managed_apple_account) > 0, false) && anytrue([for r in u.role_ou_list : contains([\"administrator\", \"organization administrator\"], lower(r.role_name))])]}";
    resource.axm_blueprint.mac = {
      configuration_ids = [ "\${axm_configuration.privacy.id}" ];
      user_ids = "\${local.owners}";
      app_ids = [ ];
      package_ids = [ ];
    };
  };
  travelPlan = {
    variable.bootstrap.type = "string";
    variable.warp.type = "string";
    locals = {
      has_list = "\${length(local.blueprints) == 1}";
      studio_devices = "\${flatten([for b in data.axm_blueprints.all.blueprints : tolist(data.axm_blueprint.members[b.id].device_ids) if b.name == \"${studioName}\"])}";
      expected = {
        ${bootstrap.name} = {
          inherit (bootstrap) identifier;
          url = if bootstrapUrl == null then "" else bootstrapUrl;
          hash = if bootstrapSha256 == null then "" else lib.toLower bootstrapSha256;
        };
        ${bootstrap.dialog.name} = { inherit (bootstrap.dialog) url identifier hash; };
        ${bootstrap.warp.name} = { inherit (bootstrap.warp) url identifier hash; };
      };
      # Stage complete settings before the owner picks the first Mac.
      # Configurations have no recipients until attached to a list.
      profiles = {
        bootstrap = "\${var.bootstrap}";
        warp = "\${var.warp}";
        services = profiles.services;
      };
      notification_payloads = "\${flatten([for path in concat([var.profile], values(local.profiles)) : regexall(\"<key>PayloadType</key>[[:space:]]*<string>com[.]apple[.]notificationsettings</string>\", file(path))])}";
      existing = "\${{for key in keys(local.profiles) : key => [for obj in data.axm_configurations.all.configurations : obj.id if obj.name == format(\"%s %s\", local.name, key)]}}";
      packages = "\${{for name in keys(local.expected) : name => [for p in data.axm_packages.all.packages : p if p.name == name]}}";
      invalid_packages = "\${[for name, matches in local.packages : name if length(matches) != 1]}";
      mismatched_packages = "\${[for name, want in local.expected : name if !alltrue([for p in local.packages[name] : try(p.url == want.url && lower(p.hash) == want.hash && toset(p.bundle_ids) == toset([want.identifier]), false)])]}";
      xcode = "\${[for app in data.axm_apps.all.apps : app.id if app.name == \"Xcode\" && !app.is_custom_app]}";
    };
    data.axm_apps.all = { };
    # Apps and Books licenses even free apps only after the organization's tax
    # status is approved (support.apple.com/guide/business/axmb43b66449). A
    # failed check warns without stopping the plan, so the travel Mac enrolls with
    # the Command Line Tools and the first sync after licensing adds Xcode.
    check.xcode_license."assert" = [
      {
        condition = "\${length(local.xcode) == 1}";
        error_message = "No licensed Xcode in Apple Business Apps and Books. The travel blueprint applies without it.";
      }
    ];
    data.axm_packages.all = { };
    resource = {
      axm_configuration.travel = {
        for_each = "\${local.profiles}";
        name = "\${local.name} \${each.key}";
        lifecycle.prevent_destroy = true;
        lifecycle.ignore_changes = [ "name" ];
        lifecycle.postcondition = {
          condition = "\${self.name == format(\"%s %s\", local.name, each.key)}";
          error_message = "A travel configuration was renamed. Reconcile it before distributing settings.";
        };
        lifecycle.precondition = {
          condition = "\${length(local.existing[each.key]) <= 1 && length(setintersection(local.existing[each.key], local.other_configs)) == 0}";
          error_message = "Duplicate or shared configuration named \${local.name} \${each.key}.";
        };
        configuration_profile = "\${sensitive(file(each.value))}";
        filename = "\${each.key}.mobileconfig";
        configured_for_platforms = [ "PLATFORM_MACOS" ];
      };
      # docs/resources/blueprint.md, internal/resources/blueprint/crud.go.
      axm_blueprint.mac = {
        configuration_ids = "\${concat([axm_configuration.privacy.id], [for k in keys(local.profiles) : axm_configuration.travel[k].id])}";
        app_ids = "\${local.xcode}";
        user_ids = [ ];
        package_ids = "\${flatten([for matches in values(local.packages) : matches[*].id])}";
      };
    };
  };
  defaults = lib.optionalAttrs manageOrganizationDefaults {
    data.axm_device_management_services.all = { };
    locals.builtin = "\${[for s in data.axm_device_management_services.all.servers : s.id if s.server_type == \"${builtinType}\"]}";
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
  };
  # OpenTofu 1.11 rejects an indexed address in removed. Move only the
  # obsolete instance so we can forget it without deleting it or relaxing
  # prevent_destroy on the other travel configurations.
  retired.moved = [
    {
      from = ''axm_configuration.travel["notifications"]'';
      to = "axm_configuration.retired_notifications";
    }
  ];
  retired.removed = [
    # Forget the old assignment resource without changing the Mac default.
    {
      from = "axm_default_device_assignment.org";
      lifecycle.destroy = false;
    }
    {
      from = "axm_configuration.retired_notifications";
      lifecycle.destroy = false;
    }
  ];
  plan = if studio then studioPlan else lib.recursiveUpdate travelPlan (defaults // retired);
in
# One value per line: OpenTofu quotes the source line in every diagnostic,
# and a single-line file put the whole configuration, the private package
# URL included, into plan output (provider migration notice, 2026-12-20).
(pkgs.formats.json { }).generate "main.tf.json" (lib.recursiveUpdate common plan)
