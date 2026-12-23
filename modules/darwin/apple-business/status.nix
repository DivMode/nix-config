{
  pkgs,
  provider,
  scope,
}:
# What Apple's built-in management has recorded for each Mac it manages. Only
# data sources, so a run can change nothing. Names, serial numbers and IDs stay
# out of the output (AGENTS.md); one value per line, as in ./configuration.nix.
let
  inherit (import ../../../bootstrap/metadata.nix) identifier;
  # Only this repository's own lists by name.
  name = "(startswith(list.name, \"nix-config \") ? list.name : \"another list\")";
in
(pkgs.formats.json { }).generate "status.tf.json" {
  terraform = {
    required_providers.axm = {
      source = provider.provider-source-address;
      version = provider.version;
    };
    backend.local = { };
  };
  provider.axm = { inherit scope; };
  data = {
    axm_apple_device_management_devices.all = { };
    axm_apple_device_management_device.each = {
      for_each = "\${toset(data.axm_apple_device_management_devices.all.devices[*].id)}";
      id = "\${each.key}";
    };
    axm_blueprints.all = { };
    axm_blueprint.each = {
      for_each = "\${toset(data.axm_blueprints.all.blueprints[*].id)}";
      id = "\${each.key}";
    };
  };
  output = {
    macs.value = "\${[for mac in data.axm_apple_device_management_device.each : {
      enrolled = mac.last_enrollment
      checked_in = mac.last_check_in_date_time
      erase = mac.device_erase_status
      macos = mac.os_version
      supervised = mac.is_supervised
      declarative = mac.is_declarative_management_enabled
      apps = try(length(mac.installed_apps), 0)
      ours = try({for app in mac.installed_apps : app.bundle_id => app.install_state... if contains([\"com.apple.dt.Xcode\", \"${identifier}\"], app.bundle_id)}, {})
      lists = [for list in data.axm_blueprint.each : ${name} if anytrue([for id in list.device_ids : contains([mac.id, mac.serial_number], id)])]
    }]}";
    lists.value = "\${[for list in data.axm_blueprint.each : {
      name = ${name}
      status = list.status
      updated = list.updated_date_time
      macs = length(list.device_ids)
      packages = length(list.package_ids)
      apps = length(list.app_ids)
      settings = length(list.configuration_ids)
    }]}";
  };
  # A check only warns, so a role without access to the log cannot hide the
  # values above.
  check.log = {
    data.axm_audit_events.recent = {
      start_timestamp = "\${timeadd(plantimestamp(), \"-24h\")}";
      end_timestamp = "\${plantimestamp()}";
    };
    "assert" = {
      condition = "\${length(data.axm_audit_events.recent.events) == 0}";
      error_message = "Apple's log, last 24 hours:\n\${join(\"\\n\", [for event in data.axm_audit_events.recent.events : join(\" \", [for v in [event.event_date_time, event.event_type, event.subject_type, event.outcome] : coalesce(v, \"-\")])])}";
    };
  };
}
