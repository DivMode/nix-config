# Exercise the generated plan without credentials or an Apple API connection.
variables {
  serial        = "FIXTURE"
  peer_serial   = "STUDIO"
  profile       = "main.tf.json"
  bootstrap     = "main.tf.json"
  warp          = "main.tf.json"
}

mock_provider "axm" {
  mock_data "axm_organization_device" {
    defaults = { serial_number = "FIXTURE", status = "ASSIGNED", released_from_org_date_time = null }
  }
  mock_data "axm_device_management_services" {
    defaults = {
      servers = [{
        id                = "builtin"
        server_type       = "APPLE_MDM"
        type              = "mdmServers"
        server_name       = "built in"
        created_date_time = ""
        updated_date_time = ""
      }]
    }
  }
  mock_data "axm_organization_device_assigned_server_information" {
    defaults = { server_name = "built in", server_id = "builtin", server_type = "APPLE_MDM" }
  }
  mock_data "axm_device_management_service" {
    defaults = { default_product_families = ["MAC"] }
  }
  mock_data "axm_configurations" {
    defaults = { configurations = [] }
  }
  mock_data "axm_blueprints" {
    defaults = { blueprints = [] }
  }
  mock_data "axm_apps" {
    defaults = {
      apps = [{
        id = "licensed", name = "Xcode", type = "apps", app_store_url = "", bundle_id = "",
        is_custom_app = false, supported_os = ["MAC_OS"], version = "", website_url = ""
      }]
    }
  }
  mock_data "axm_packages" {
    defaults = { packages = @valid@ }
  }
}

run "assigned_before_enrollment" {
  command = plan
  assert {
    condition = (
      axm_blueprint.mac[0].device_ids == toset(["FIXTURE"]) &&
      axm_blueprint.mac[0].package_ids == toset(["id-installer", "id-warp"]) &&
      axm_blueprint.mac[0].app_ids == toset(["licensed"]) &&
      toset(keys(axm_configuration.travel)) == toset(["bootstrap", "notifications", "services", "warp"]) &&
      length(axm_blueprint.mac[0].user_ids) == 0 &&
      length(axm_blueprint.mac[0].user_group_ids) == 0
    )
    error_message = "The blueprint must target this Mac alone, without users or groups."
  }
}

run "no_device_yet" {
  command = plan
  variables { serial = "" }
  assert {
    condition     = length(axm_blueprint.mac) == 0 && length(data.axm_organization_device.mac) == 0
    error_message = "Apple Business rejects a blueprint without members, so an unset serial must create none."
  }
}

run "mini_already_in_studio_blueprint" {
  command = plan
  override_data {
    target = data.axm_blueprints.all
    values = {
      blueprints = [{
        id = "studio", name = "nix-config mac-studio", type = "", status = "",
        description = "", app_license_deficient = false, created_date_time = "", updated_date_time = ""
      }]
    }
  }
  override_data {
    target = data.axm_blueprint.peer
    values = { device_ids = ["FIXTURE"] }
  }
  expect_failures = [axm_blueprint.mac]
}

run "drop_enrollment" {
  command = plan
  variables { bootstrap = "" }
  assert {
    condition     = toset(keys(axm_configuration.travel)) == toset(["notifications", "services", "warp"]) && axm_blueprint.mac[0].device_ids == toset(["FIXTURE"])
    error_message = "Dropping enrollment must leave the device attached."
  }
}

run "unregistered_package" {
  command = plan
  variables { serial = "" }
  override_data {
    target = data.axm_packages.all
    values = { packages = [] }
  }
  expect_failures = [axm_configuration.privacy]
}

run "wrong_signed_hash" {
  command = plan
  override_data {
    target = data.axm_packages.all
    values = { packages = @stale@ }
  }
  expect_failures = [axm_configuration.privacy]
}

run "missing_xcode_license" {
  command = plan
  override_data {
    target = data.axm_apps.all
    values = { apps = [] }
  }
  expect_failures = [check.xcode_license]
  assert {
    condition     = length(axm_blueprint.mac[0].app_ids) == 0 && axm_blueprint.mac[0].device_ids == toset(["FIXTURE"])
    error_message = "A missing Xcode license must warn and still assign the mini without apps."
  }
}

run "unassigned" {
  command = plan
  override_data {
    target = data.axm_organization_device.mac
    values = { serial_number = "FIXTURE", status = "UNASSIGNED", released_from_org_date_time = null }
  }
  expect_failures = [data.axm_organization_device.mac]
}

run "other_service" {
  command = plan
  override_data {
    target = data.axm_organization_device_assigned_server_information.mac
    values = { server_name = "other", server_id = "other", server_type = "MDM" }
  }
  expect_failures = [data.axm_organization_device_assigned_server_information.mac]
}

run "wrong_id" {
  command = plan
  override_data {
    target = data.axm_organization_device_assigned_server_information.mac
    values = { server_name = "other", server_id = "other", server_type = "APPLE_MDM" }
  }
  expect_failures = [data.axm_organization_device_assigned_server_information.mac]
}

run "duplicate_configurations" {
  command = plan
  override_data {
    target = data.axm_configurations.all
    values = {
      configurations = [for id in ["one", "two"] : {
        id                       = id
        name                     = "nix-config travel-mac"
        type                     = ""
        configuration_type       = "CUSTOM_SETTING"
        configured_for_platforms = ["PLATFORM_MACOS"]
        created_date_time        = ""
        updated_date_time        = ""
      }]
    }
  }
  expect_failures = [axm_configuration.privacy]
}

run "duplicate_blueprints" {
  command = plan
  override_data {
    target = data.axm_blueprints.all
    values = {
      blueprints = [for id in ["one", "two"] : {
        id                    = id
        name                  = "nix-config travel-mac"
        status                = ""
        description           = ""
        app_license_deficient = false
        created_date_time     = ""
        updated_date_time     = ""
      }]
    }
  }
  expect_failures = [axm_blueprint.mac]
}

run "mac_default_elsewhere" {
  command = plan
  override_data {
    target = data.axm_device_management_service.builtin
    values = { default_product_families = [] }
  }
  expect_failures = [data.axm_device_management_service.builtin]
}
