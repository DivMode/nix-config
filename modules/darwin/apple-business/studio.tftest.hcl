# No ADE assignment, travel credentials, packages or Apps and Books license.
variables {
  serial      = "STUDIO"
  peer_serial = "MINI"
  target      = "device"
  account     = ""
  profile     = "main.tf.json"
}

mock_provider "axm" {
  mock_data "axm_configurations" {
    defaults = { configurations = [] }
  }
  mock_data "axm_blueprints" {
    defaults = {
      blueprints = [{
        id = "travel", name = "nix-config travel-mac", type = "", status = "",
        description = "", app_license_deficient = false, created_date_time = "", updated_date_time = ""
      }]
    }
  }
  mock_data "axm_blueprint" {
    defaults = { device_ids = ["MINI"], user_ids = [] }
  }
  mock_data "axm_organization_device" {
    defaults = { serial_number = "STUDIO", released_from_org_date_time = null }
  }
  mock_data "axm_users" {
    defaults = {
      users = [{
        id = "owner", managed_apple_account = "managed", email = "contact",
        type = "", status = "", first_name = "", middle_name = "", last_name = "",
        department = "", division = "", cost_center = "", job_title = "", employee_number = "",
        created_date_time = "", updated_date_time = "", start_date_time = "",
        is_external_user = false, phone_numbers = [], role_ou_list = []
      }]
    }
  }
  mock_data "axm_apple_device_management_devices" {
    defaults = { devices = [] }
  }
}

run "studio_device" {
  command = plan
  assert {
    condition = (
      axm_blueprint.mac.device_ids == toset(["STUDIO"]) &&
      length(axm_blueprint.mac.user_ids) == 0 && length(axm_blueprint.mac.user_group_ids) == 0 &&
      length(axm_blueprint.mac.app_ids) == 0 && length(axm_blueprint.mac.package_ids) == 0
    )
    error_message = "The Studio must target only its own device, with no travel software."
  }
}

run "studio_account" {
  command = plan
  variables {
    target  = "user"
    account = "managed"
  }
  assert {
    condition = (
      axm_blueprint.mac.user_ids == toset(["owner"]) &&
      length(axm_blueprint.mac.device_ids) == 0 && length(data.axm_organization_device.mac) == 0
    )
    error_message = "The user target must resolve the Managed Apple Account and ignore device assignment."
  }
}

run "studio_before_enrollment" {
  command = plan
  variables {
    serial  = ""
    account = "managed"
  }
  assert {
    condition     = length(axm_blueprint.mac.device_ids) == 0 && length(axm_blueprint.mac.user_ids) == 0 && length(data.axm_blueprint.peer) == 0
    error_message = "An unset serial must never fall back to account assignment."
  }
}

run "unknown_account" {
  command = plan
  variables {
    target  = "user"
    account = "contact"
  }
  expect_failures = [axm_blueprint.mac]
}

run "same_declared_serial" {
  command = plan
  variables { peer_serial = "STUDIO" }
  expect_failures = [axm_blueprint.mac]
}

run "studio_already_in_travel_blueprint" {
  command = plan
  override_data {
    target = data.axm_blueprint.peer
    values = { device_ids = ["STUDIO"], user_ids = [] }
  }
  expect_failures = [axm_blueprint.mac]
}

# The Studio was previously assigned as the mini. Travel sync has not yet
# applied the replacement serial, so the old device is still a recipient.
run "travel_serial_changed_before_travel_sync" {
  command = plan
  variables {
    serial      = "MINI"
    peer_serial = "REPLACEMENT"
  }
  override_data {
    target = data.axm_organization_device.mac
    values = { serial_number = "MINI", released_from_org_date_time = null }
  }
  expect_failures = [axm_blueprint.mac]
}

run "mini_enrolled_with_studio_account" {
  command = plan
  variables {
    target  = "user"
    account = "managed"
  }
  override_data {
    target = data.axm_apple_device_management_devices.mini
    values = {
      devices = [{
        id = "enrollment", serial_number = "MINI", enrolled_user_id = "owner", type = "",
        device_capacity = "", device_name = "", installed_app_count = 0, model = "", product_family = ""
      }]
    }
  }
  expect_failures = [axm_blueprint.mac]
}
