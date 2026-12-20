{
  lib,
  pkgs,
  provider,
  scope,
  manageOrganizationDefaults,
}:
let
  # v1.16.0 docs/data-sources/device_management_services.md and
  # internal/resources/device_management_services/data_source.go expose
  # internal/client/mdm_servers.go's serverType as servers[*].server_type.
  builtinType = "APPLE_MDM";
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
  base = {
    terraform = {
      required_providers.axm = {
        source = provider.provider-source-address;
        version = provider.version;
      };
      # init supplies the absolute path. Each Mac owns its own objects and
      # only one owns the organization singleton, so no state is shared.
      backend.local = { };
    };
    provider.axm = { inherit scope; };
    variable.profile.type = "string";

    # docs/resources/configuration.md and internal/resources/configuration/crud.go
    # take raw XML in customSettingsValues, not a base64 string.
    resource.axm_configuration.privacy = {
      name = "nix-config profile test";
      configuration_profile = "\${file(var.profile)}";
      filename = "nix-config.mobileconfig";
      configured_for_platforms = [ "PLATFORM_MACOS" ];
    };
  };
  mac = {
    variable.serial.type = "string";
    locals = {
      name = "nix-config \${var.serial}";
      configurations = matches "configurations";
      blueprints = matches "blueprints";
      builtin = "\${[for s in data.axm_device_management_services.all.servers : s.id if s.server_type == \"${builtinType}\"]}";
    };
    data.axm_configurations.all = { };
    data.axm_blueprints.all = { };
    import = [
      (adopt "configurations" "axm_configuration.privacy")
      (adopt "blueprints" "axm_blueprint.mac")
    ];
    # docs/data-sources/organization_device.md uses the serial as the GET
    # key. Check the returned identity before assigning this blueprint.
    data.axm_organization_device.mac = {
      id = "\${var.serial}";
      lifecycle.postcondition = [
        {
          condition = "\${self.serial_number == var.serial && self.released_from_org_date_time == null}";
          error_message = "This Mac must belong to Apple Business and match the local serial number.";
        }
        {
          condition = "\${self.status == \"ASSIGNED\"}";
          error_message = "This Mac's assignment status is \${self.status}. Assign it to built-in Apple Business management.";
        }
      ];
    };
    # docs/data-sources/organization_device_assigned_server_information.md
    # reports the ADE assignment, which exists before enrollment.
    data.axm_device_management_services.all = { };
    data.axm_organization_device_assigned_server_information.mac = {
      device_id = "\${data.axm_organization_device.mac.id}";
      lifecycle.precondition = {
        condition = "\${length(local.builtin) == 1}";
        error_message = "Expected exactly one built-in Apple Business service of type ${builtinType}.";
      };
      lifecycle.postcondition = {
        condition = "\${self.server_type == \"${builtinType}\" && self.server_id == local.builtin[0]}";
        error_message = "This Mac is assigned to \${self.server_name} (\${self.server_type}, ID \${self.server_id}). Expected built-in Apple Business management (ID \${local.builtin[0]}).";
      };
    };
    resource = {
      axm_configuration.privacy = {
        name = "\${local.name}";
        lifecycle.precondition = unique "configurations";
      };
      # docs/resources/blueprint.md, internal/resources/blueprint/crud.go.
      axm_blueprint.mac = {
        name = "\${local.name}";
        lifecycle.precondition = unique "blueprints";
        configuration_ids = [ "\${axm_configuration.privacy.id}" ];
        device_ids = [ "\${data.axm_organization_device_assigned_server_information.mac.device_id}" ];
      };
    };
  };
  defaults = lib.optionalAttrs manageOrganizationDefaults {
    data.axm_device_management_service.builtin.id = "\${data.axm_organization_device_assigned_server_information.mac.server_id}";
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
  render = value: pkgs.writeText "main.tf.json" (builtins.toJSON value);
in
{
  main = render (lib.recursiveUpdate base (lib.recursiveUpdate mac defaults));
  probe = render base;
}
